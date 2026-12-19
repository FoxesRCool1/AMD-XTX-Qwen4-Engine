//! Paired host/device replay of one synthetic permutation. The index list
//! is always device-resident. Each Q8 block occupies 2,176 bytes per plane.
use super::*;

const BLOCKS: u32 = 32768;
const VECTORS: u32 = 136;
const BYTES: u64 = BLOCKS as u64 * 4352;
const SEED: u32 = 0x9ca5cafe;
const SHADER: &str = "xp_rf_q8";

#[repr(C)]
#[derive(Clone, Copy)]
struct Push {
    kv: u64,
    ids: u64,
    dst: u64,
    blocks: u32,
    pad: u32,
}
// SAFETY: three buffer addresses followed by two u32 fields, as in xp_rf_q8.
unsafe impl Args for Push {}

fn block(i: u32, scatter: bool) -> u32 {
    if !scatter {
        return i;
    }
    // A permutation of 15-bit indices, with no change in bytes or request count.
    let x = ((i ^ (i >> 6)) * 19927) & (BLOCKS - 1);
    let x = ((x ^ (x >> 8)) * 25841) & (BLOCKS - 1);
    x ^ (x >> 5)
}

fn source(b: u32, w: u32) -> u32 {
    ((w / VECTORS) * BLOCKS + b) * VECTORS + w % VECTORS
}

fn reference(i: u32, scatter: bool) -> u32 {
    let b = block(i / 8, scatter);
    let wave = i % 8;
    let mut total = 0u32;
    for w in (wave * 32..wave * 32 + 32).chain(256..if wave == 0 { 272 } else { 256 }) {
        for lane in 0..4 {
            total = total.wrapping_add(memory::value(4 * source(b, w) + lane, SEED));
        }
    }
    total
}

pub(super) fn benchmark(g: &Gpu, key: &str) -> Result<()> {
    let dma = key == "dma_h2d";
    let host = key.starts_with("host_");
    let scatter = key.ends_with("scattered");
    let id_bytes = u64::from(BLOCKS) * 4;
    let mut mapped = g.buffer(Heap::Host, BYTES + id_bytes)?;
    // SAFETY: this private coherent allocation has not been submitted.
    let (src, list) = unsafe { mapped.bytes_mut() }.split_at_mut(BYTES as usize);
    for (i, w) in src.chunks_exact_mut(4).enumerate() {
        w.copy_from_slice(&memory::value(i as u32, SEED).to_le_bytes());
    }
    for (i, w) in list.chunks_exact_mut(4).enumerate() {
        w.copy_from_slice(&block(i as u32, scatter).to_le_bytes());
    }
    let local = g.buffer(Heap::Device, BYTES)?;
    let ids = g.buffer(Heap::Device, id_bytes)?;
    g.once(|r| {
        if !dma && !host {
            r.copy(&mapped, 0, &local, 0, BYTES);
        }
        r.copy(&mapped, BYTES, &ids, 0, id_bytes);
        r.barrier();
    })?;
    let result = if dma {
        let mut r = g.record_span()?;
        r.copy(&mapped, 0, &local, 0, BYTES);
        let work = Work {
            shader: "vkCmdCopyBuffer",
            read: BYTES,
            write: BYTES,
            footprint: BYTES,
            ..Work::default()
        };
        measure(g, key, "span", work, &[r.finish()?], || {
            check(g, &local, |i| memory::value(i as u32, SEED))
        })
    } else {
        let kernel = g.kernel(SHADER, kernels::XP_RF_Q8, 32, &[])?;
        let sink = u64::from(BLOCKS) * 8 * 4;
        let dst = g.buffer(Heap::Device, sink)?;
        let mut r = g.record_span()?;
        let args = Push {
            kv: if host { mapped.addr } else { local.addr },
            ids: ids.addr,
            dst: dst.addr,
            blocks: BLOCKS,
            pad: 0,
        };
        r.dispatch(&kernel, [BLOCKS, 1, 1], &args);
        let work = Work {
            shader: SHADER,
            groups: BLOCKS,
            local: 256,
            iters: 1,
            footprint: BYTES,
            read: BYTES,
            sink,
            ..Work::default()
        };
        let result = measure(g, key, "span", work, &[r.finish()?], || {
            check(g, &dst, |i| reference(i as u32, scatter))
        });
        g.free(dst);
        g.destroy_kernel(kernel);
        result
    };
    g.free(ids);
    g.free(local);
    g.free(mapped);
    result
}

#[test]
fn same_blocks_and_last_bytes() {
    let mut ids: Vec<_> = (0..BLOCKS).map(|i| block(i, true)).collect();
    assert!(ids.windows(2).filter(|p| p[0] + 1 == p[1]).count() < 100);
    ids.sort_unstable();
    assert!(ids.into_iter().eq(0..BLOCKS));
    assert_eq!(source(0, VECTORS), BLOCKS * VECTORS);
    assert_eq!((u64::from(source(BLOCKS - 1, 271)) + 1) * 16, BYTES);
    assert_eq!(BYTES, 142606336);
}

/// One Q8 plane for a representative early and late transfer of the serial
/// 280-page sweep. No dispatch or readback inside the transfer interval.
pub(super) fn sweep(g: &Gpu, key: &str) -> Result<()> {
    let n: u64 = key.rsplit('_').next().unwrap().parse().unwrap();
    let bytes = n * 544;
    let mut host = g.buffer(Heap::Host, bytes)?;
    let device = g.buffer(Heap::Device, bytes)?;
    // SAFETY: this coherent allocation is private and no submission is active.
    for (i, w) in unsafe { host.bytes_mut() }.chunks_exact_mut(4).enumerate() {
        w.copy_from_slice(&memory::value(i as u32, SEED).to_le_bytes());
    }
    let download = key.starts_with("kv_d2h");
    if download {
        g.once(|r| {
            r.copy(&host, 0, &device, 0, bytes);
            r.barrier();
        })?;
        // SAFETY: the upload fence completed. Poison the expected destination.
        unsafe { host.bytes_mut() }.fill(0);
    }
    let (src, dst) = if download {
        (&device, &host)
    } else {
        (&host, &device)
    };
    let mut r = g.record_span()?;
    r.copy(src, 0, dst, 0, bytes);
    if download {
        r.barrier_host();
    }
    let work = Work {
        shader: "vkCmdCopyBuffer",
        read: bytes,
        write: bytes,
        footprint: bytes,
        ..Work::default()
    };
    let result = measure(g, key, "span", work, &[r.finish()?], || {
        check(g, dst, |i| memory::value(i as u32, SEED))
    });
    g.free(device);
    g.free(host);
    result
}
