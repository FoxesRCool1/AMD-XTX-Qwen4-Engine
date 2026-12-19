//! Compare the actual GPU selections from identical f32 indexer queries and
//! f16 pooled keys. No decoder, weights, Q8 writer or attention pairing.
use super::*;

// Each dispatch ends at the requested depth, including the last prompt
// position. Exercise both ordinary and sliced top-k and all block phases.
#[test]
#[ignore = "needs the GPU"]
fn prefill_decode_topk_at_depth() {
    const COLS: u32 = 64;
    const BLOCKS: u32 = 262144;
    const K: usize = TOP_BLOCKS as usize;
    let g = Gpu::new().unwrap();
    println!(
        "{} driver={} split KT={SCORE_MM_KT} k={K}",
        g.name, g.driver_version
    );
    let kernels = AttnKernels::with_xp(&g, false).unwrap();
    let mut arena = g.arena(Heap::Device, 144 << 20).unwrap();
    let mut alloc = |size| arena.alloc(size).unwrap().addr;
    let step = alloc(256);
    let pooled = alloc(u64::from(BLOCKS) * 256);
    let iq = alloc(u64::from(COLS) * 512 * 4);
    let tiles = alloc(u64::from(COLS) * 512 * 4);
    let scores = alloc(u64::from(COLS) * u64::from(BLOCKS) * 4);
    let sel_words = COLS as usize * (K + 4);
    let sel = alloc(sel_words as u64 * 4);
    let buf = &arena.buffer;
    let mut staging = Staging::new(&g, 4 << 20).unwrap();
    let mut put = |at, data: &[u8]| {
        for (i, chunk) in data.chunks(2 << 20).enumerate() {
            staging
                .upload(&g, buf, at - buf.addr + ((i as u64) << 21), chunk)
                .unwrap();
            staging.flush(&g).unwrap();
        }
    };
    let read = |at, words: usize| {
        let mut data = vec![0; words * 4];
        g.download(buf, at - buf.addr, &mut data).unwrap();
        data
    };
    let mut seed = 23u32;
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
    };
    let keys: Vec<u8> = (0..BLOCKS * 128)
        .flat_map(|_| reference::ops::f32_to_f16(random() * 4.).to_le_bytes())
        .collect();
    put(pooled, &keys);
    let mut queries: Vec<f32> = (0..COLS * 512).map(|_| random() * 2.2).collect();
    // A fully tied row checks that both implementations prefer low IDs.
    queries[..512].fill(0.);
    put(iq, &bytes(&queries));

    let mut mismatches = 0;
    let mut controls = 0;
    for (depth, stride) in [
        (81920, 32768),
        (131072, 32768),
        (262144, 65536),
        (524289, 196608),
        (573440, 196608),
        (573504, 196608),
        (655360, 196608),
        (786432, BLOCKS),
        (917504, BLOCKS),
        (1000000, BLOCKS),
        (1048576, BLOCKS),
    ] {
        // The deep decode kernel handles up to four positions at once.
        // The first step also addresses the whole 64-column prefill round.
        let steps: Vec<u8> = (depth - COLS..depth)
            .step_by(4)
            .flat_map(u32::to_le_bytes)
            .collect();
        put(step, &steps);
        let mut baseline = Vec::new();
        for (name, split) in [
            ("decode", None),
            ("split", Some(true)),
            ("f16-control", Some(false)),
        ] {
            if split.is_some() {
                put(tiles, &bytes(&queries));
            }
            let mut r = g.record(false).unwrap();
            r.fill(
                buf,
                scores - buf.addr,
                u64::from(stride) * u64::from(COLS) * 4,
                u32::MAX,
            );
            r.barrier();
            if let Some(split) = split {
                kernels.record_iq16(&mut r, tiles, COLS, split);
                r.barrier();
                kernels.record_score_mm(
                    &mut r,
                    step,
                    tiles,
                    pooled,
                    scores,
                    stride,
                    depth / 4,
                    COLS,
                    split,
                );
            } else if depth > 131072 {
                for c in (0..u64::from(COLS)).step_by(4) {
                    kernels.record_score(
                        &mut r,
                        step + c,
                        iq + c * 512 * 4,
                        pooled,
                        scores + c * u64::from(stride) * 4,
                        stride,
                        4,
                        true,
                    );
                }
            } else {
                kernels.record_score(&mut r, step, iq, pooled, scores, stride, COLS, false);
            }
            r.barrier_host();
            g.run(&r.finish().unwrap()).unwrap();
            // Sliced top-k overwrites scores. Capture each path's inputs
            // first so we can distinguish scoring drift from a selector bug.
            let raw = f32s(&read(scores, (stride * COLS) as usize));
            let mut r = g.record(false).unwrap();
            r.fill(buf, sel - buf.addr, sel_words as u64 * 4, u32::MAX);
            r.barrier();
            kernels.record_topk(&mut r, step, scores, sel, sel + K as u64 * 4, stride, COLS);
            r.barrier_host();
            g.run(&r.finish().unwrap()).unwrap();
            let ids: Vec<u32> = read(sel, sel_words)
                .chunks_exact(4)
                .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
                .collect();
            let mut changed = 0;
            let mut swaps = 0;
            let mut last = 0;
            for (c, row) in ids.chunks_exact(K + 4).enumerate() {
                let pos = depth - COLS + c as u32;
                let nv = (pos + 1) as usize / 4;
                let sc = &raw[c * stride as usize..][..nv];
                assert!(sc.iter().all(|s| s.is_finite() && *s >= 0.));
                assert_eq!(row[K], TOP_BLOCKS, "{name} pos={pos}");
                assert_eq!(&row[..K], top_k(sc, K), "{name} selector pos={pos}");
                if split.is_none() {
                    baseline.push(row[..K].to_vec());
                } else {
                    let missed = baseline[c]
                        .iter()
                        .filter(|id| row[..K].binary_search(id).is_err())
                        .count();
                    changed += usize::from(missed > 0);
                    swaps += missed;
                    if c + 1 == COLS as usize {
                        last = missed;
                    }
                    if split == Some(true) && missed > 0 {
                        let lost: Vec<_> = baseline[c]
                            .iter()
                            .filter(|id| !row[..K].contains(id))
                            .collect();
                        let added: Vec<_> = row[..K]
                            .iter()
                            .filter(|id| !baseline[c].contains(id))
                            .collect();
                        println!("split pos={pos} lost={lost:?} added={added:?}");
                    }
                }
            }
            println!(
                "{name} depth={depth} rows={COLS} changed={changed} swaps={swaps} final_swaps={last}"
            );
            match split {
                Some(true) => mismatches += changed,
                Some(false) => controls += changed,
                None => {}
            }
        }
    }
    kernels.destroy(&g);
    assert!(
        controls > 0,
        "rounded-query control did not exercise a selection change"
    );
    assert_eq!(
        mismatches, 0,
        "split prefill and decode selected different blocks"
    );
}
