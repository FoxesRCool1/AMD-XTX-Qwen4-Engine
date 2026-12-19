//! PLE storage belongs to one generation. A prompt and its weights are immutable
//! for that lifetime, so position and count identify a prefetched slice.
use crate::decode::{MAX_COLS, MAX_VERIFY_COLS, trace};
use model::{Weights, ple};
use rayon::prelude::*;

// Enough tokens to reuse local bigrams while leaving several tasks per chunk.
const TILE: usize = 128;

pub(super) fn prompt(
    w: &Weights,
    ids: &[u32],
    pos: usize,
    n: usize,
    mut dst: Vec<f32>,
) -> Vec<f32> {
    // This can run concurrently with the previous chunk. Use an independent
    // host interval so gathering cannot advance the submission trace's gap.
    let started = trace::rf_gather().then(trace::mono);
    // Growing from a short header chunk must not double the configured budget.
    let len = n * ple::WIDTH;
    dst.reserve_exact(len.saturating_sub(dst.len()));
    dst.resize(len, 0.0);
    dst.par_chunks_mut(TILE * ple::WIDTH)
        .enumerate()
        .for_each(|(i, part)| {
            let start = pos + i * TILE;
            let end = start + part.len() / ple::WIDTH;
            ple::prompt_into(w, &ids[..start], &ids[start..end], part);
        });
    if let Some(t) = started {
        let end = trace::mono();
        let bytes = len * size_of::<f32>();
        eprintln!(
            "pf_trace rf_gather pos={pos} n={n} t={t:.9} end={end:.9} cpu_us={:.3} bytes={bytes}",
            (end - t) * 1e6,
        );
    }
    dst
}

pub(super) fn window(w: &Weights, history: &[u32], ids: &[u32], dst: &mut Vec<f32>) {
    assert!(ids.len() <= MAX_VERIFY_COLS);
    let len = ids.len().max(MAX_COLS) * ple::WIDTH;
    dst.reserve_exact(len.saturating_sub(dst.len()));
    dst.resize(ids.len() * ple::WIDTH, 0.0);
    ple::window_into(w, history, ids, dst);
}

#[test]
fn parallel_tiles_resumes_and_rejected_drafts_match_original_gathers() {
    let Some(path) = model::gguf::locate::model() else {
        return;
    };
    let w = Weights::open(path).unwrap();
    let mut ids: Vec<u32> = (0..2111).map(|i| (i * i + 3 * i) % 41).collect();
    for pos in [1, 127, 254, 1024, 1999] {
        ids[pos..pos + 3].copy_from_slice(&[w.cfg.ple_eos, w.cfg.ple_image, 248057]);
    }
    let scalar = |ids: &[u32]| {
        ple::rows_for_sequence(&w.cfg, ids)
            .iter()
            .flat_map(|r| ple::embedding(&w, r))
            .map(f32::to_bits)
            .collect::<Vec<_>>()
    };
    let reference = scalar(&ids);
    let mut buf = Vec::new();
    for (pos, n) in [
        (0, 2048),
        (1, 127),
        (127, 1024),
        (5, 2048),
        (1920, 191),
        (3, 1),
    ] {
        buf = prompt(&w, &ids, pos, n, buf);
        assert!(
            buf.iter()
                .map(|x| x.to_bits())
                .eq(reference[pos * ple::WIDTH..(pos + n) * ple::WIDTH]
                    .iter()
                    .copied())
        );
    }
    let mut win = Vec::new();
    window(&w, &ids[..127], &[7; MAX_VERIFY_COLS], &mut win);
    let ptr = win.as_ptr();
    // The rejected suffix and any old bytes in the larger window are discarded.
    for (pos, n) in [
        (127, 1),
        (128, 3),
        (0, 2),
        (1025, 4),
        (121, MAX_VERIFY_COLS),
    ] {
        window(&w, &ids[..pos], &ids[pos..pos + n], &mut win);
        assert_eq!(ptr, win.as_ptr());
        assert!(
            win.iter()
                .map(|x| x.to_bits())
                .eq(reference[pos * ple::WIDTH..(pos + n) * ple::WIDTH]
                    .iter()
                    .copied())
        );
    }
}
