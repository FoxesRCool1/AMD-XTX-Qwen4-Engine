//! Where an expert batch keeps its pieces in the prefill scratch.

use super::*;

/// What a batch keeps for all of its tokens, beside the residual.
#[derive(Clone, Copy, Default)]
pub(in crate::decode::prefill) struct Wide {
    /// f32 [token][2048]: shared expert, then the sublayer's output until the next layer's first mixer.
    pub(in crate::decode::prefill) out: u64,
    /// f32 [token][4]: inject logits of the MoE sublayer.
    pub(super) inj: u64,
    /// f16 token tiles of the experts' input.
    pub(super) x16: u64,
    pub(super) sgate: u64,
    pub(super) ids: u64,
    pub(super) wts: u64,
}

impl Wide {
    /// The pieces and their bytes for `u` tokens, in the order of [`Wide::at`].
    pub(in crate::decode::prefill) fn bytes(u: u32) -> [u64; 6] {
        let t = u64::from(u);
        let slots = t * N_USED as u64 * 4;
        [
            t * 2048 * 4,
            t * 16,
            gemm::x_bytes(u, 2048),
            t * SG * 4,
            slots,
            slots,
        ]
    }
    pub(in crate::decode::prefill) fn at([out, inj, x16, sgate, ids, wts]: [u64; 6]) -> Wide {
        Wide {
            out,
            inj,
            x16,
            sgate,
            ids,
            wts,
        }
    }
    pub(in crate::decode::prefill) fn moved(self, o: u64) -> Wide {
        Wide::at([self.out, self.inj, self.x16, self.sgate, self.ids, self.wts].map(|x| x + o))
    }
}

/// Scratch of the routed experts of a batch, at the start of the prefill scratch.
pub(super) struct ExpertS {
    /// Pair tiles of the experts' input (K = 2048), then f32 [pair][SLICE_COLS] of a down slice.
    pub(super) x16p: u64,
    pub(super) h16: u64,
    pub(super) pair_of_slot: u64,
    pub(super) slot_of_pair: u64,
    pub(super) items: u64,
    /// u32 [1,024 slots][expert]: the sort's counts, then places.
    pub(super) counts: u64,
}
pub(super) fn expert_s(base: u64, u: u32) -> (ExpertS, u64) {
    let mut b = Bump(base);
    let pairs = max_pairs(u);
    let parts = window::partitions(u);
    let slice = u64::from(pairs) * u64::from(window::columns(u, parts)) * 4;
    let s = ExpertS {
        x16p: b.take(gemm::x_bytes(window::capacity(pairs, parts), 2048).max(slice)),
        h16: b.take(gemm::x_bytes(pairs, FF)),
        pair_of_slot: b.take(u64::from(u * N_USED) * 4),
        slot_of_pair: b.take(u64::from(pairs) * 4),
        items: b.take(u64::from(max_items(u)) * 16),
        counts: b.take(u64::from((u * N_USED).div_ceil(1024)) * 256 * 4),
    };
    (s, b.0 - base)
}
/// Bytes of the experts' scratch for a batch of `u` tokens.
pub(in crate::decode::prefill) fn expert_bytes(u: u32, stream: bool) -> u64 {
    expert_s(0, u).1 + if stream { stream::BYTES } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatches_stay_inside_the_grid_limit() {
        for u in [2048, 4096, BATCH_MAX] {
            for (_, n) in experts::gather_ranges(max_pairs(u)) {
                assert!(n / 2 <= 65535, "{u}");
            }
            assert!(max_items(u) <= 65535 && u <= 65535);
        }
    }

    #[test]
    fn experts_share_the_chunk_scratch() {
        for (t, u) in [
            (1024, 2048),
            (1024, 4096),
            (2048, 4096),
            (2048, 8192),
            (2048, BATCH_MAX),
        ] {
            let (a, plan) = Prefill::logical(None, 262144, 106496, t, u);
            assert!(
                expert_bytes(u, xtx::eligible(None, t, u)) <= a.res,
                "{t} {u}"
            );
            // the rest of the batch lies behind it, each piece inside the buffer
            let w = a.wide;
            for (at, n) in [w.out, w.inj, w.x16, w.sgate, w.ids, w.wts]
                .into_iter()
                .zip(Wide::bytes(u))
            {
                assert!(at >= a.res + u64::from(u) * 8192 * 4 && at + n <= plan.bytes());
            }
        }
    }
}
