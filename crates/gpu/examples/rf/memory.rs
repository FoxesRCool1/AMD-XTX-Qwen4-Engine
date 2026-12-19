//! Logical stream traffic. Two separate 256 MiB surfaces rotate for each VRAM operation.
//! The smaller reads sweep a working set repeatedly with two vector strides.
use super::*;

const SURFACE: u64 = 256 << 20;
const GRID: u32 = 1024 * 256;
const SHADER: &str = "xp_rf_stream";

#[repr(C)]
#[derive(Clone, Copy)]
struct Push {
    a: u64,
    b: u64,
    dst: u64,
    steps: u32,
    mask: u32,
    stride: u32,
    seed: u32,
    shift: u32,
    pad: u32,
}
// SAFETY: three device addresses and six packed u32 fields, matching xp_rf_stream.
unsafe impl Args for Push {}

pub(super) fn value(index: u32, seed: u32) -> u32 {
    let x = index.wrapping_add(seed);
    let x = (x ^ (x >> 16)).wrapping_mul(0x7feb352d);
    let x = (x ^ (x >> 15)).wrapping_mul(0x846ca68b);
    ((x ^ (x >> 16)) & 0x87ff_ffff) | 0x3800_0000
}

#[derive(Clone, Copy)]
struct Shape {
    op: u32,
    footprint: u64,
    stride: u32,
    visits: u64,
}

impl Shape {
    fn new(key: &str) -> Self {
        if key.starts_with("cache_") {
            let f = key.split('_').collect::<Vec<_>>();
            let footprint: u64 = f[1].parse().unwrap();
            let stride = f[2][1..].parse().unwrap();
            assert!(footprint.is_power_of_two() && (16384..=SURFACE).contains(&footprint));
            return Self {
                op: 0,
                footprint,
                stride,
                visits: footprint.max(64 << 20),
            };
        }
        let op = match key {
            "vram_read" => 0,
            "vram_write" => 1,
            "vram_copy" => 2,
            "vram_triad" => 3,
            _ => unreachable!(),
        };
        Self {
            op,
            footprint: SURFACE,
            stride: 1,
            visits: SURFACE,
        }
    }

    fn work(self) -> Work {
        Work {
            shader: SHADER,
            spec: self.op,
            groups: GRID / 256,
            local: 256,
            iters: (self.visits / 16) as u32 / GRID,
            footprint: self.footprint,
            stride: self.stride,
            read: self.visits * [1, 0, 1, 2][self.op as usize],
            write: if self.op == 0 { 0 } else { self.visits },
            sink: if self.op == 0 {
                u64::from(GRID) * 16
            } else {
                0
            },
            ..Work::default()
        }
    }

    fn source(self, j: u32) -> u32 {
        let n = (self.footprint / 16) as u32;
        (j * self.stride + j / n) & (n - 1)
    }

    fn expected(self, i: u32, seed: u32) -> u32 {
        match self.op {
            0 => {
                let mut sum = 0u32;
                for k in 0..self.work().iters {
                    let j = i / 4 + k * GRID;
                    sum = sum.wrapping_add(value(4 * self.source(j) + i % 4, seed));
                }
                sum
            }
            1 => value(i, seed + 2),
            2 => value(i, seed),
            3 => {
                let a = f32::from_bits(value(i, seed));
                let b = f32::from_bits(value(i, seed + 1));
                b.mul_add(0.375, a).to_bits()
            }
            _ => unreachable!(),
        }
    }
}

struct Buffers {
    a: Buffer,
    b: Option<Buffer>,
    out: Buffer,
    seed: u32,
}

impl Buffers {
    fn new(g: &Gpu, init: &gpu::Kernel, shape: Shape, seed: u32) -> Result<Self> {
        let bytes = shape.footprint;
        let a = g.buffer(Heap::Device, bytes)?;
        let b = if shape.op == 3 {
            Some(g.buffer(Heap::Device, bytes)?)
        } else {
            None
        };
        let plan = shape.work();
        let out = g.buffer(Heap::Device, plan.write + plan.sink)?;
        let n = (bytes / 16) as u32;
        let grid = n.min(GRID);
        assert!(n.is_multiple_of(grid) && grid.is_multiple_of(256));
        g.once(|r| {
            for (i, dst) in std::iter::once(&a).chain(b.iter()).enumerate() {
                let args = Push {
                    a: dst.addr,
                    b: dst.addr,
                    dst: dst.addr,
                    steps: n / grid,
                    mask: n - 1,
                    stride: 1,
                    seed: seed + i as u32,
                    shift: n.ilog2(),
                    pad: 0,
                };
                r.dispatch(init, [grid / 256, 1, 1], &args);
            }
            r.fill(&out, 0, out.size, 0xbaad_f00d);
            r.barrier();
        })?;
        Ok(Self { a, b, out, seed })
    }

    fn record<'g>(&self, g: &'g Gpu, k: &gpu::Kernel, shape: Shape) -> Result<Commands<'g>> {
        let mut r = g.record_span()?;
        let n = (shape.footprint / 16) as u32;
        let w = shape.work();
        let args = Push {
            a: self.a.addr,
            b: self.b.as_ref().map_or(self.a.addr, |v| v.addr),
            dst: self.out.addr,
            steps: w.iters,
            mask: n - 1,
            stride: shape.stride,
            seed: self.seed + 2,
            shift: n.ilog2(),
            pad: 0,
        };
        r.dispatch(k, [w.groups, 1, 1], &args);
        r.finish()
    }

    fn free(self, g: &Gpu) {
        g.free(self.a);
        if let Some(b) = self.b {
            g.free(b);
        }
        g.free(self.out);
    }
}

pub(super) fn stream(g: &Gpu, key: &str) -> Result<()> {
    let shape = Shape::new(key);
    let init = g.kernel(SHADER, kernels::XP_RF_STREAM, 32, &[1])?;
    let kernel = g.kernel(SHADER, kernels::XP_RF_STREAM, 32, &[shape.op])?;
    let phases = if key.starts_with("cache_") { 1 } else { 2 };
    let mut buffers = Vec::new();
    let mut commands = Vec::new();
    for i in 0..phases {
        let b = Buffers::new(g, &init, shape, 0x01234567 + i * 0x3456789)?;
        commands.push(b.record(g, &kernel, shape)?);
        buffers.push(b);
    }
    let result = measure(g, key, "span", shape.work(), &commands, || {
        let mut digest = 0u64;
        for b in &buffers {
            digest =
                digest.rotate_left(13) ^ check(g, &b.out, |i| shape.expected(i as u32, b.seed))?;
        }
        Ok(digest)
    });
    drop(commands);
    for b in buffers {
        b.free(g);
    }
    g.destroy_kernel(kernel);
    g.destroy_kernel(init);
    result
}

#[test]
fn stream_counts_and_addresses() {
    for (name, multiplier) in [("read", 1), ("write", 1), ("copy", 2), ("triad", 3)] {
        let w = Shape::new(&format!("vram_{name}")).work();
        assert_eq!(w.read + w.write, SURFACE * multiplier);
    }
    let shape = Shape::new("cache_16384_s17");
    let mut ids: Vec<_> = (0..1024).map(|j| shape.source(j)).collect();
    ids.sort_unstable();
    assert!(ids.into_iter().eq(0..1024));
    assert_eq!(shape.source(1024), 1);
    assert!((0..1024).all(|i| f32::from_bits(value(i, 42)).is_normal()));
}
