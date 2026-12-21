use super::*;

impl<'g> Decoder<'g> {
    /// The routed experts of all chunks of a batch, added to the shared expert's output.
    pub(super) fn pf_experts(&self, r: &mut Recorder<'g>, pf: &Prefill, w: &MoeW, parts: &[Part]) {
        let borrowed = pf.a.xn16 != pf.buf.addr;
        let narrow = !borrowed && pf.narrow.is_some();
        let k = if narrow {
            pf.narrow.as_ref()
        } else {
            pf.batch.as_ref()
        }
        .expect("built for batches");
        let width = if narrow { 8192 } else { pf_batch() };
        let origin = pf.a.xn16;
        let limit = if borrowed {
            self.sweep
                .as_ref()
                .unwrap()
                .workspace(parts.iter().map(|p| p.nr).sum())
                .unwrap()
                .1
        } else {
            pf.a.res
        };
        let wide = &pf.a.wide;
        let end = parts.last().unwrap();
        let n = end.at + routed_tokens(end.nr);
        let (s, bytes) = expert_s(origin, width);
        assert!(origin + bytes <= limit);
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
        let partitions = window::partitions(width);
        let chained = if partitions > 1 {
            window::record(
                self,
                r,
                k,
                w,
                wide,
                &s,
                pairs,
                items,
                partitions,
                origin + bytes,
                limit,
            )
        } else {
            r.phase("moe_gather");
            // A 16K batch can exceed 65535 workgroups in X. Split at a
            // complete 64-pair tile. Each launch reads the same token matrix
            // and a disjoint slot list, writing its own 4096-byte pair range.
            for (start, count) in gather_ranges(pairs) {
                r.dispatch(
                    &k.gather,
                    [count / 2, 1, 1],
                    &Gather16Args {
                        x: wide.x16,
                        slot_of_pair: s.slot_of_pair + u64::from(start) * 4,
                        dst: s.x16p + u64::from(start) * 4096,
                        pairs: count,
                        kg: 128,
                    },
                );
            }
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
                || !self.pf_fragments(r, k, w, &s, items, rows, origin + bytes, limit, 0, true);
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
            !direct && w.down_host
        };
        r.barrier();
        let row_bytes = w.down.ty.row_bytes(FF as u64);
        let cols = window::columns(width, partitions);
        if w.gu_host && k.prefetch.is_some() && width > 8192 {
            assert!(chained, "lost V7 streaming");
        }
        for first in (0..2048).step_by(cols as usize) {
            if first > 0 {
                r.barrier();
            }
            r.phase("moe_down");
            if chained {
                stream::down(r, k, w, &s, items, first, origin + bytes, cols);
            } else {
                r.dispatch(
                    &k.down,
                    [cols / 64, items, 1],
                    &ExpArgs {
                        w: w.down.addr + u64::from(first) * row_bytes,
                        w_stride: w.down.stride,
                        items: s.items,
                        b: s.h16,
                        c: s.x16p,
                        row_bytes: row_bytes as u32,
                        k: FF,
                        c_stride: cols,
                        pad: 0,
                        b_lo: 0,
                    },
                );
            }
            r.barrier();
            r.phase("moe_combine");
            r.dispatch(
                &k.combine,
                [cols / 256, n, 1],
                &SliceArgs {
                    ys: s.x16p,
                    wts: wide.wts,
                    sh: wide.out,
                    sg: wide.sgate,
                    out: wide.out,
                    map: s.pair_of_slot,
                    sg_stride: SG as u32,
                    first,
                    cols,
                    pad: 0,
                },
            );
        }
    }
}

pub(super) fn gather_ranges(pairs: u32) -> impl Iterator<Item = (u32, u32)> {
    let count = if pairs / 2 > 65535 { 65536 } else { pairs };
    [(0, count), (count, pairs - count)]
        .into_iter()
        .filter(|&(_, n)| n != 0)
}

#[test]
fn dispatched_gather_matches_contiguous_tiles() {
    for n in 1..=BATCH_MAX {
        let pairs = max_pairs(n);
        let mut done = 0;
        for (start, len) in gather_ranges(pairs) {
            assert_eq!(start, done);
            assert!(len > 0 && len / 2 <= 65535 && len.is_multiple_of(64));
            for q in [0, 1, 63, 64, len - 1] {
                for g in [0, 1, 127] {
                    let addr = |p: u32| u64::from(((p >> 6) * 128 + g) * 64 + (p & 63)) * 32;
                    assert_eq!(addr(start + q), u64::from(start) * 4096 + addr(q));
                }
            }
            done += len;
        }
        assert_eq!(done, pairs);
        if n <= 8192 {
            assert_eq!(gather_ranges(pairs).count(), 1);
        }
    }
}
