//! Detail only. Capture the eight chosen expert IDs per token after routing.
//! The existing barrier at the end of the MoE block precedes workspace reuse.
//! Only aggregate histograms leave this module, never the ID streams.

use super::*;

const START: u64 = 1024;
const TEMP: u64 = 128 * 1024;
const PAIR_BYTES: u64 = N_USED as u64 * 4;
const _: () = {
    assert!(START >= stage_stats::PLE_END as u64);
    assert!(TEMP >= stage_stats::SCRATCH_MAX);
    assert!(TEMP + PF_MAX as u64 * PAIR_BYTES <= EXACT_MAX as u64 * 8192 * 4);
    assert!(START + N_LAYER as u64 * 64 * PAIR_BYTES <= 64 * 2048 * 4);
};

fn routed(pf: &Prefill, n: u32) -> u32 {
    if pf.moe_mv {
        n.next_multiple_of(ATT_ROUND)
    } else {
        routed_tokens(n)
    }
}

fn bytes(pf: &Prefill, n: u32) -> u64 {
    u64::from(routed(pf, n)) * PAIR_BYTES
}

pub(in crate::decode::prefill) fn capture_ids(r: &mut Recorder, pf: &Prefill, il: usize, n: u32) {
    assert!(!pf.exact && il < N_LAYER);
    let a = &pf.a;
    let ids = moe_s(a.fam, pf_max().into(), a.wbig, pf.exp_split).0.ids;
    let size = bytes(pf, n);
    assert!(ids + size <= a.fam + a.fam_bytes);
    r.phase("diagnostic");
    // Layer zero precedes PLE. Hold its row beyond the DC3 bitmap in
    // exact-mode scratch until the PLE input has been consumed.
    let (dst, offset) = if il == 0 {
        (&pf.buf, a.xn32 - pf.buf.addr + TEMP)
    } else {
        (&pf.ple_emb, START + il as u64 * size)
    };
    r.copy(&pf.buf, ids - pf.buf.addr, dst, offset, size);
}

pub(in crate::decode::prefill) fn finish_first(r: &mut Recorder, pf: &Prefill, n: u32) {
    r.phase("diagnostic");
    r.copy(
        &pf.buf,
        pf.a.xn32 - pf.buf.addr + TEMP,
        &pf.ple_emb,
        START,
        bytes(pf, n),
    );
}

/// All PLE inputs have been consumed. Batch routing uses its own wide
/// buffer, live across the PLE until the next router writes its first row.
pub(in crate::decode::prefill) fn batch_ids(
    r: &mut Recorder,
    pf: &Prefill,
    ids: u64,
    il: usize,
    n: u32,
) {
    let size = bytes(pf, n);
    let dst = START + il as u64 * size;
    assert!(il < N_LAYER && dst + size <= pf.ple_emb.size);
    assert!(ids >= pf.buf.addr && ids + size <= pf.buf.addr + pf.buf.size);
    r.phase("diagnostic");
    r.copy(&pf.buf, ids - pf.buf.addr, &pf.ple_emb, dst, size);
    r.barrier();
}

fn histogram(row: &[u8], real: u32) -> Result<([u32; 256], [u32; 256])> {
    let mut total = [0; 256];
    let mut useful = [0; 256];
    if row.len() < (real as u64 * PAIR_BYTES) as usize
        || !row.len().is_multiple_of(PAIR_BYTES as usize)
    {
        return Err(gpu::Error::Missing("truncated routed ID row".into()));
    }
    for (i, b) in row.chunks_exact(4).enumerate() {
        let id = u32::from_le_bytes(b.try_into().unwrap()) as usize;
        if id >= total.len() {
            return Err(gpu::Error::Missing("invalid routed expert ID".into()));
        }
        total[id] += 1;
        if i < (real * N_USED) as usize {
            useful[id] += 1;
        }
    }
    Ok((total, useful))
}

pub(in crate::decode::prefill) fn emit(
    gpu: &Gpu,
    pf: &Prefill,
    pos: u32,
    n: u32,
    lines: &mut String,
) -> Result<()> {
    // Mapped BAR only, after barrier_host and the original submission fence.
    assert_eq!(pf.ple_emb.heap, Heap::Bar);
    let size = bytes(pf, n) as usize;
    let mut rows = vec![0; N_LAYER * size];
    gpu.download(&pf.ple_emb, START, &mut rows)?;
    let routed = routed(pf, n);
    for (layer, row) in rows.chunks_exact(size).enumerate() {
        let (total, useful) = histogram(row, n)?;
        writeln!(
            lines,
            "pf_trace rf_moe pos={pos} layer={layer} n={n} routed={routed} counts={} real_counts={}",
            csv(&total), csv(&useful)
        ).unwrap();
    }
    Ok(())
}

#[test]
fn rf_histograms_include_dummy_rows_separately() {
    let mut row = (0..24u32)
        .chain(0..8)
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    let (total, real) = histogram(&row, 3).unwrap();
    assert_eq!(total.iter().sum::<u32>(), 32);
    assert_eq!(real.iter().sum::<u32>(), 24);
    assert_eq!((total[0], real[0], total[255]), (2, 1, 0));
    row[..4].copy_from_slice(&256u32.to_le_bytes());
    assert!(histogram(&row, 3).is_err());
    assert!(histogram(&[], 1).is_err());
}

#[test]
fn rf_diagnostic_regions_are_bounded() {
    for chunk in (64..=PF_MAX).step_by(64) {
        let size = u64::from(chunk) * PAIR_BYTES;
        assert!(START + N_LAYER as u64 * size <= u64::from(chunk) * 2048 * 4);
        assert!(TEMP + size <= u64::from(EXACT_MAX) * 8192 * 4);
    }
}

#[test]
fn rf_real_and_routed_rows_for_http_tails() {
    // The final prompt token goes through the first decode step.
    for (prompt, start, real, routed, pad) in [
        (4096u32, 2048, 2047, 2048, 2048),
        (500000, 499712, 287, 288, 320),
    ] {
        assert_eq!(start + real + 1, prompt);
        assert_eq!(real.next_multiple_of(ATT_ROUND), pad);
        assert_eq!(routed_tokens(real), routed);
        assert!(super::sample(start, 2048, Some(90112)));
        let row = (0..routed * N_USED)
            .flat_map(|i| (i % 256).to_le_bytes())
            .collect::<Vec<_>>();
        let (all, useful) = histogram(&row, real).unwrap();
        assert_eq!(all.iter().sum::<u32>(), routed * N_USED);
        assert_eq!(useful.iter().sum::<u32>(), real * N_USED);
        assert!(all.iter().zip(useful).all(|(&x, y)| x >= y));
    }
}
