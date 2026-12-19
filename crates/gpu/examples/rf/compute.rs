//! Arithmetic throughput and the cost of small dispatch sequences.
use super::*;

const GROUPS: u32 = 2048;
const LANES: u32 = GROUPS * 256;
const WAVE: u32 = 32;
const MULTIPLIER: f32 = 1.0 + 1.0 / 1024.0;

#[repr(C)]
#[derive(Clone, Copy)]
struct Push {
    dst: u64,
    iters: u32,
    seed: u32,
}
// SAFETY: address and two 32-bit words in the scalar layouts of all three shaders.
unsafe impl Args for Push {}

fn work(matrix: bool, iters: u32) -> u64 {
    let count = u64::from(LANES) * u64::from(iters);
    if matrix {
        count / u64::from(WAVE) * 4 * (2 * 16 * 16 * 16)
    } else {
        count * 8 * 2
    }
}

fn reference(matrix: bool, serial: bool, iters: u32, seed: u32, id: u32) -> u32 {
    if matrix {
        // Eight accumulator elements per lane. Sum the four products per element.
        let q = (id / WAVE + seed) % 8 + 1;
        return ((iters * (q + 4) * (q + 16)) as f32 * 0.25).to_bits();
    }
    let a = f32::from_bits(seed);
    let mut v: [f32; 8] = std::array::from_fn(|j| ((id % 256) + 1 + j as u32 * 32) as f32 / 256.0);
    for _ in 0..iters {
        for j in 0..8 {
            let k = if serial { 0 } else { j };
            v[k] = v[k].mul_add(a, a - 1.0);
        }
    }
    assert!(v.iter().all(|x| x.is_finite()));
    v.into_iter().fold(0u32, |s, x| s.wrapping_add(x.to_bits()))
}

pub(super) fn arithmetic(g: &Gpu, key: &str) -> Result<()> {
    let matrix = key == "fp16_matrix";
    let serial = key == "fp32_dependent";
    let iters = if matrix { 256 } else { 1024 };
    let seed = if matrix { 17 } else { MULTIPLIER.to_bits() };
    let spec = [serial as u32];
    let (shader, spv, specialization) = if matrix {
        ("xp_rf_matrix", kernels::XP_RF_MATRIX, &spec[..0])
    } else {
        ("xp_rf_fma", kernels::XP_RF_FMA, &spec[..])
    };
    let kernel = g.kernel(shader, spv, WAVE, specialization)?;
    let bytes = u64::from(LANES) * 4;
    let out = g.buffer(Heap::Device, bytes)?;
    let mut r = g.record_span()?;
    r.dispatch(
        &kernel,
        [GROUPS, 1, 1],
        &Push {
            dst: out.addr,
            iters,
            seed,
        },
    );
    let commands = [r.finish()?];
    let plan = Work {
        shader,
        spec: spec[0],
        groups: GROUPS,
        local: 256,
        iters,
        flops: work(matrix, iters),
        sink: bytes,
        ..Work::default()
    };
    let expected: [u32; 256] =
        std::array::from_fn(|i| reference(matrix, serial, iters, seed, i as u32));
    let result = measure(g, key, "span", plan, &commands, || {
        check(g, &out, |i| expected[i % 256])
    });
    drop(commands);
    g.free(out);
    g.destroy_kernel(kernel);
    result
}

const CHAIN: u32 = 64;

fn dispatch_reference(index: usize, width: usize, serial: bool) -> u32 {
    let last = index / width;
    let mut val = (index % width) as u32;
    let start = if serial { 0 } else { last };
    for j in start..=last {
        val = val.wrapping_mul(0x9e3779b9) ^ j as u32;
    }
    val
}

pub(super) fn dispatch(g: &Gpu, key: &str) -> Result<()> {
    let fields = key.split('_').collect::<Vec<_>>();
    let groups: u32 = fields[1].parse().unwrap();
    let serial = fields[2] == "chain";
    let barrier = fields[2] != "independent";
    let marker = fields[3];
    let shader = "xp_rf_dispatch";
    let kernel = g.kernel(shader, kernels::XP_RF_DISPATCH, WAVE, &[])?;
    let width = groups * WAVE;
    let bytes = u64::from(width * CHAIN) * 4;
    let out = g.buffer(Heap::Device, bytes)?;
    let mut r = match marker {
        "span" => g.record_span()?,
        "each" => g.record(true)?,
        "none" => g.record(false)?,
        _ => unreachable!(),
    };
    for index in 0..CHAIN {
        if index != 0 && barrier {
            r.barrier();
        }
        r.dispatch(
            &kernel,
            [groups, 1, 1],
            &Push {
                dst: out.addr,
                iters: index,
                seed: serial as u32,
            },
        );
    }
    let commands = [r.finish()?];
    let plan = Work {
        shader,
        groups,
        local: WAVE,
        iters: CHAIN,
        sink: bytes,
        ..Work::default()
    };
    let result = measure(g, key, marker, plan, &commands, || {
        check(g, &out, |i| dispatch_reference(i, width as usize, serial))
    });
    drop(commands);
    g.free(out);
    g.destroy_kernel(kernel);
    result
}

#[test]
fn arithmetic_counts_and_sinks() {
    assert_eq!(work(true, 256), 137438953472);
    assert_eq!(work(false, 1024), 8589934592);
    assert_eq!(
        reference(true, false, 256, 17, 0),
        (64f32 * 6. * 18.).to_bits()
    );
    let f = |dependent| reference(false, dependent, 1024, MULTIPLIER.to_bits(), 13);
    assert_ne!(f(false), f(true));
    assert_ne!(
        dispatch_reference(103, 32, false),
        dispatch_reference(103, 32, true)
    );
    assert_eq!(
        dispatch_reference(3, 32, false),
        dispatch_reference(3, 32, true)
    );
}
