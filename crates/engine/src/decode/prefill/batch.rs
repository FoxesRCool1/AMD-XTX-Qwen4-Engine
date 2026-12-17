//! Expert batches: several prefill chunks in one pass over the layers, with the routed experts run once
//! per layer for all of them.
//!
//! A chunk of 2,048 tokens gives an expert 64 tokens on average, half of what one work item of the expert
//! GEMMs takes, and its weights are decoded for each of them. Over 8,192 tokens the items are nearly full.
//! Everything else (mixers, GDN, attention, router, shared expert) still runs chunk by chunk with the
//! scratch of one chunk, in the same order within a layer, and every expert product sums the same terms
//! in the same order: a batch leaves the same bits as its chunks run one after another.
//!
//! What outlives a chunk within a layer is kept for the whole batch: the residual, the experts' input as
//! f16 tiles, routes, gate logits and the sublayer's output. While the experts run, no chunk scratch
//! is alive, so their operands share its place; the down product runs in [`SLICES`] column slices to fit
//! where its inputs were.
//!
//! The idea is from scoria's macro batches (`THIRD-PARTY-NOTICES.md`).

use super::run::trunk_layers;
use super::*;
use crate::decode::ckpt::Saved;

mod layout;
use layout::expert_s;
pub(super) use layout::{Wide, expert_bytes};

/// Column slices of the down product.
const SLICES: u32 = 2;
const SLICE_COLS: u32 = 2048 / SLICES;
/// Floats between the gate logits of two tokens (the GEMM writes rows of 64).
const SG: u64 = 64;

args!(SortBatchArgs {
    ids: u64,
    pair_of_slot: u64,
    slot_of_pair: u64,
    items: u64,
    counts: u64,
    slots: u32,
    max_pairs: u32,
    max_items: u32,
    pad: u32
});
args!(Gather16Args {
    x: u64,
    slot_of_pair: u64,
    dst: u64,
    pairs: u32,
    kg: u32
});
args!(SliceArgs {
    ys: u64,
    wts: u64,
    sh: u64,
    sg: u64,
    out: u64,
    map: u64,
    sg_stride: u32,
    first: u32,
    cols: u32,
    pad: u32
});

pub(super) struct Kernels {
    sort: [Kernel; 3],
    gate_up: Kernel,
    down: Kernel,
    gather: Kernel,
    combine: Kernel,
}
impl Kernels {
    pub(super) fn new(gpu: &Gpu) -> Result<Kernels> {
        let sort = |stage| {
            let spv = kernels::PF_MOE_SORT_BATCH;
            gpu.kernel("pf_moe_sort_batch", spv, 32, &[stage])
        };
        // the types `model::verify` admits; tiles one k-step ahead, row tiles of an item together
        let gate_up = kernels::GEMM_EXPGU_IQ4_XS;
        let down = kernels::GEMM_EXP_Q4_K;
        Ok(Kernels {
            sort: [sort(0)?, sort(1)?, sort(2)?],
            gate_up: gpu.kernel("gemm_expgu_iq4_xs", gate_up, 32, &[256, 1])?,
            down: gpu.kernel("gemm_exp_q4_k", down, 32, &[0, 1, 0, 1])?,
            gather: gpu.kernel("pf_moe_gather16", kernels::PF_MOE_GATHER16, 32, &[])?,
            combine: gpu.kernel("pf_moe_combine", kernels::PF_MOE_COMBINE, 32, &[])?,
        })
    }
    pub(super) fn each(self) -> impl Iterator<Item = Kernel> {
        let rest = [self.gate_up, self.down, self.gather, self.combine];
        self.sort.into_iter().chain(rest)
    }
}

/// One chunk of a batch: index of its first token, tokens with padding, real tokens.
#[derive(Clone, Copy)]
struct Part {
    at: u32,
    n: u32,
    nr: u32,
}
fn parts(nr: u32) -> Vec<Part> {
    (0..nr)
        .step_by(pf_max() as usize)
        .map(|at| {
            let real = (nr - at).min(pf_max());
            Part {
                at,
                n: real.next_multiple_of(64),
                nr: real,
            }
        })
        .collect()
}

impl Addrs {
    /// The scratch as chunk `p` of a batch sees it: its own rows of everything per token of the batch.
    fn part(&self, p: Part) -> Addrs {
        let o = u64::from(p.at);
        let res = self.res + o * 8192 * 4;
        Addrs {
            res,
            step: self.step + 4 * o,
            rounds: self.rounds + 16 * u64::from(p.at / ATT_ROUND),
            ple: self.ple + o * 2048 * 4,
            // the hidden row before the chunk: the last one of the chunk before it
            hc: if p.at == 0 { self.hc } else { res - 8192 * 4 },
            ..*self
        }
    }
    /// [`Addrs::part`] for the MoE sublayer: the mixer writes the experts' input and the shared expert
    /// its output where they stay until all chunks are through.
    fn moe_part(&self, p: Part) -> Addrs {
        let (o, w) = (u64::from(p.at), &self.wide);
        Addrs {
            mixed16: w.x16 + gemm::x_bytes(p.at, 2048),
            out: w.out + o * 2048 * 4,
            inj: [self.inj[0], w.inj + o * 16],
            ..self.part(p)
        }
    }
}

impl<'g> Decoder<'g> {
    /// Runs a batch of `nr` tokens at `pos0` whose ids, positions and PLE rows are staged. The layers are
    /// split over as many submissions as the batch has chunks, so that none holds the card longer than a
    /// chunk does. Returns the timings of all of them and the address of the residual.
    pub(super) fn run_batch(
        &self,
        pf: &mut Prefill,
        nr: u32,
        pos0: u32,
        mtp: bool,
    ) -> Result<(Option<gpu::Timings>, u64)> {
        let base = pf.a;
        let parts = parts(nr);
        pf.ring_end = Some(tier::ring_end(pos0, nr.next_multiple_of(64)));
        let n_layers = trunk_layers();
        let groups = parts.len();
        let mut sum: Option<gpu::Timings> = None;
        let mut result = Ok(());
        for g in 0..groups {
            let layers = n_layers * g / groups..n_layers * (g + 1) / groups;
            let record = || {
                let mut r: Recorder<'g> = if self.span && !self.timed {
                    self.gpu.record_span()?
                } else {
                    self.gpu.record(self.timed)?
                };
                self.record_batch(&mut r, pf, &base, &parts, pos0, mtp, layers);
                r.barrier_host();
                r.finish()
            };
            result = record()
                .and_then(|cmd| self.gpu.run(&cmd))
                .map(|t| match (&mut sum, t) {
                    (Some(s), Some(t)) => {
                        s.total_us += t.total_us;
                        s.each.extend(t.each);
                        s.barriers.extend(t.barriers);
                    }
                    (s, t) => *s = t,
                });
            if result.is_err() {
                break;
            }
        }
        pf.a = base;
        pf.ring_end = None;
        result.map(|()| (sum, base.res))
    }

    /// Records the trunk layers `layers` of a batch; the first ones come with the embedding, the last ones
    /// with the MTP cells.
    #[allow(clippy::too_many_arguments)]
    fn record_batch(
        &self,
        r: &mut Recorder<'g>,
        pf: &mut Prefill,
        base: &Addrs,
        parts: &[Part],
        pos0: u32,
        mtp: bool,
        layers: std::ops::Range<usize>,
    ) {
        let (first, last) = (layers.start == 0, layers.end == trunk_layers());
        // the MoE output of the layer before, which the residual does not have yet
        let moe_out = |p: Part| {
            let a = base.moe_part(p);
            Combine {
                out: a.out,
                inj: a.inj[1],
            }
        };
        if first {
            if mtp {
                self.pf_hidden_before(r, pf);
                r.barrier();
            }
            for &p in parts {
                let a = base.part(p);
                let args = EmbedArgs {
                    step: a.step,
                    emb: self.ple.emb,
                    res: a.res,
                };
                r.dispatch(&self.k.ple.embed, [8, p.n, 1], &args);
            }
            r.barrier();
        }
        for il in layers {
            let l = &self.layers[il];
            if il == 1 {
                for &p in parts {
                    pf.a = base.part(p);
                    self.pf_combine(r, pf, p.n, moe_out(p));
                    r.barrier();
                    self.pf_ple(r, pf, pf.a.res, p.n, p.nr);
                    r.barrier();
                    self.save_ahead(r, pos0 + p.at + p.nr, Saved::Ple);
                }
            }
            for &p in parts {
                pf.a = base.part(p);
                let a = pf.a;
                // layer 1 starts after the combine above, as in a single chunk
                let pending = (il > 1).then(|| moe_out(p));
                self.pf_mixer(r, pf, &l.hc_attn, p.n, a.res, pending, a.inj[0]);
                r.barrier();
                match &l.mixer {
                    Mixer::Gdn(w, st) => self.pf_gdn(r, pf, w, *st, p.n, p.nr),
                    Mixer::Attn(w, c) => self.pf_attn(r, pf, w, c, p.n, p.nr, pos0 + p.at, il / 4),
                }
                r.barrier();
                // this layer's state stands at the end of the chunk until the next chunk's turn
                self.save_ahead(r, pos0 + p.at + p.nr, Saved::Layer(il));
                let pending = Some(Combine {
                    out: a.out,
                    inj: a.inj[0],
                });
                pf.a = base.moe_part(p);
                self.pf_mixer(r, pf, &l.hc_ffn, p.n, a.res, pending, pf.a.inj[1]);
                r.barrier();
                let w = &base.wide;
                let o = u64::from(p.at);
                let mut s = moe_s(pf.a.fam, pf_max() as u64, pf.a.wbig, pf.exp_split).0;
                s.sgate = w.sgate + o * SG * 4;
                s.ids = w.ids + o * N_USED as u64 * 4;
                s.wts = w.wts + o * N_USED as u64 * 4;
                let sd = self.pf_moe_dense(r, pf, &l.moe, &s, p.n, routed_tokens(p.nr));
                r.barrier();
                self.pf_mul(r, pf, &sd, p.n);
                r.barrier();
            }
            pf.a = *base;
            self.pf_experts(r, pf, &l.moe, parts);
            r.barrier();
        }
        if last {
            for &p in parts {
                pf.a = base.part(p);
                self.pf_combine(r, pf, p.n, moe_out(p));
            }
            if mtp {
                for &p in parts {
                    r.barrier();
                    pf.a = base.part(p);
                    self.pf_mtp(r, pf, p.n, p.nr, pf.a.res);
                    r.barrier();
                    self.save_ahead(r, pos0 + p.at + p.nr, Saved::Mtp);
                }
            }
            r.barrier();
            for &p in parts {
                let row = base.part(p).res + u64::from(p.nr - 1) * 8192 * 4 - pf.buf.addr;
                self.save_ahead(r, pos0 + p.at + p.nr, Saved::Hidden(&pf.buf, row));
            }
        }
    }

    /// The routed experts of all chunks of a batch, added to the shared expert's output.
    fn pf_experts(&self, r: &mut Recorder<'g>, pf: &Prefill, w: &MoeW, parts: &[Part]) {
        let k = pf.batch.as_ref().expect("built for batches");
        let wide = &pf.a.wide;
        let end = parts.last().unwrap();
        let n = end.at + routed_tokens(end.nr);
        let (s, bytes) = expert_s(pf.buf.addr, pf_batch());
        assert!(pf.buf.addr + bytes <= pf.a.res);
        let (pairs, items) = (max_pairs(n), max_items(n));
        let slots = n * N_USED;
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
        self.pf_gate_up(
            r,
            &k.gate_up,
            [FF / 64, items, 1],
            w,
            s.items,
            s.x16p,
            s.h16,
        );
        r.barrier();
        let row_bytes = w.down.ty.row_bytes(FF as u64);
        for first in (0..2048).step_by(SLICE_COLS as usize) {
            if first > 0 {
                r.barrier();
            }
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
            r.barrier();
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
