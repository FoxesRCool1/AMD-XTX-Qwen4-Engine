use super::*;

impl<'g> Decoder<'g> {
    /// The routed experts of all chunks of a batch, added to the shared expert's output.
    pub(super) fn pf_experts(&self, r: &mut Recorder<'g>, pf: &Prefill, w: &MoeW, parts: &[Part]) {
        let k = pf.batch.as_ref().expect("built for batches");
        let wide = &pf.a.wide;
        let end = parts.last().unwrap();
        let n = end.at + routed_tokens(end.nr);
        let (s, bytes) = expert_s(pf.buf.addr, pf_batch());
        assert!(pf.buf.addr + bytes <= pf.a.res);
        let (pairs, items) = (max_pairs(n), max_items(n));
        let slots = n * N_USED;
        r.phase("moe_sort");
        for (stage, kernel) in k.sort.iter().enumerate() {
            if stage > 0 {
                r.barrier();
            }
            let blocks = if stage == 1 { 1 } else { slots.div_ceil(1024) };
            r.dispatch(
                kernel,
                [blocks, 1, 1],
                &SortBatchArgs {
                    ids: wide.ids,
                    pair_of_slot: s.pair_of_slot,
                    slot_of_pair: s.slot_of_pair,
                    items: s.items,
                    counts: s.counts,
                    slots,
                    max_pairs: pairs,
                    max_items: items,
                    pad: 0,
                },
            );
        }
        r.barrier();
        r.phase("moe_gather");
        r.dispatch(
            &k.gather,
            [pairs * 128 / 256, 1, 1],
            &Gather16Args {
                x: wide.x16,
                slot_of_pair: s.slot_of_pair,
                dst: s.x16p,
                pairs,
                kg: 128,
            },
        );
        r.barrier();
        assert_eq!(
            (w.gate.ty, w.up.ty, w.down.ty),
            (GgmlType::IQ4_XS, GgmlType::IQ4_XS, GgmlType::Q4_K)
        );
        r.phase("moe_gate_up");
        #[cfg(not(all(test, feature = "kv-replay")))]
        let rows = 64;
        #[cfg(all(test, feature = "kv-replay"))]
        let rows = k.gate_rows;
        let direct = k.prefetch.is_none()
            || !self.pf_fragments(r, k, w, &s, items, rows, pf.buf.addr + bytes, pf.a.res);
        if direct {
            self.pf_gate_up(
                r,
                &k.gate_up,
                [FF / rows, items, 1],
                w,
                s.items,
                s.x16p,
                s.h16,
            );
        }
        r.barrier();
        let row_bytes = w.down.ty.row_bytes(FF as u64);
        let chained = !direct && w.down_host;
        for first in (0..2048).step_by(SLICE_COLS as usize) {
            if first > 0 {
                r.barrier();
            }
            r.phase("moe_down");
            if chained {
                stream::down(r, k, w, &s, items, first, pf.buf.addr + bytes);
            } else {
                r.dispatch(
                    &k.down,
                    [SLICE_COLS / 64, items, 1],
                    &ExpArgs {
                        w: w.down.addr + u64::from(first) * row_bytes,
                        w_stride: w.down.stride,
                        items: s.items,
                        b: s.h16,
                        c: s.x16p,
                        row_bytes: row_bytes as u32,
                        k: FF,
                        c_stride: SLICE_COLS,
                        pad: 0,
                        b_lo: 0,
                    },
                );
            }
            r.barrier();
            r.phase("moe_combine");
            r.dispatch(
                &k.combine,
                [SLICE_COLS / 256, n, 1],
                &SliceArgs {
                    ys: s.x16p,
                    wts: wide.wts,
                    sh: wide.out,
                    sg: wide.sgate,
                    out: wide.out,
                    map: s.pair_of_slot,
                    sg_stride: SG as u32,
                    first,
                    cols: SLICE_COLS,
                    pad: 0,
                },
            );
        }
    }
}
