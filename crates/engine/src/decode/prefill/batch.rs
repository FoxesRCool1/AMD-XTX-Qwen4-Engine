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

use super::*;
use crate::decode::ckpt::Saved;
mod experts;
mod layout;
mod stream;
#[cfg(all(test, feature = "kv-replay"))]
pub(super) mod sweep;
mod window;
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
    #[cfg(all(test, feature = "kv-replay"))]
    gate_rows: u32,
    down: Kernel,
    gather: Kernel,
    combine: Kernel,
    prefetch: Option<Kernel>,
    chain: Option<Kernel>,
}
mod pipelines;

/// One chunk of a batch, with its start, padded count and real token count.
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
        ples: &[f32],
    ) -> Result<(Option<gpu::Timings>, u64)> {
        let ordinary = pf.a;
        let base = if borrow::enabled(pf_batch()) && nr > 8192 {
            self.borrow_layout(pf, nr, pos0)?
        } else {
            ordinary
        };
        let parts = parts(nr);
        let strip = borrow::ple_cap(pf_batch());
        let segmented = nr > strip;
        pf.ring_end = Some(tier::ring_end(pos0, nr.next_multiple_of(64)));
        #[cfg(all(test, feature = "kv-replay"))]
        if sweep::variants::selected(pos0) {
            assert_eq!(nr, 8192);
            let result = sweep::variants::run(self, pf, &parts, pos0);
            pf.a = base;
            pf.ring_end = None;
            return result.map(|()| (None, base.res));
        }
        let n_layers = N_LAYER;
        let groups = parts.len();
        let mut sum: Option<gpu::Timings> = None;
        let mut result = Ok(());
        let extra = if segmented {
            nr.div_ceil(strip) as usize
        } else {
            0
        };
        for g in 0..groups + extra {
            let from = g * strip as usize;
            if g > 0 && g < extra {
                let end = (from + strip as usize).min(nr as usize);
                pf.stage_rows(
                    ((end - from) as u32).next_multiple_of(64),
                    &ples[from * 2048..end * 2048],
                );
            }
            let index = g.saturating_sub(extra);
            let start = usize::from(segmented);
            let layers = start + (n_layers - start) * index / groups
                ..start + (n_layers - start) * (index + 1) / groups;
            pf.a = base;
            let record = || {
                let mut r: Recorder<'g> = if self.kv_trace() {
                    self.kv_recorder(pos0)?
                } else if self.span && !self.timed {
                    self.gpu.record_span()?
                } else {
                    self.gpu.record(self.timed)?
                };
                if g < extra {
                    if g == 0 {
                        self.record_batch(&mut r, pf, &base, &parts, pos0, mtp, 0..1);
                    }
                    // Each strip sees the same preceding residual and convolution
                    // history as the original loop, with a CPU-visible fence.
                    for &p in parts
                        .iter()
                        .filter(|p| (from as u32..from as u32 + strip).contains(&p.at))
                    {
                        pf.a = base.part(p);
                        pf.a.ple = base.ple + u64::from(p.at - from as u32) * 8192;
                        let a = base.moe_part(p);
                        r.phase("residual");
                        self.pf_combine(
                            &mut r,
                            pf,
                            p.n,
                            Combine {
                                out: a.out,
                                inj: a.inj[1],
                            },
                        );
                        r.barrier();
                        r.phase("ple");
                        self.pf_ple(&mut r, pf, pf.a.res, p.n, p.nr);
                        r.barrier();
                        self.save_ahead(&mut r, pos0 + p.at + p.nr, Saved::Ple);
                    }
                } else {
                    self.record_batch(&mut r, pf, &base, &parts, pos0, mtp, layers);
                }
                r.barrier_host();
                r.finish()
            };
            let start = self.kv_trace().then(trace::mono);
            result = record()
                .and_then(|mut cmd| match start {
                    Some(t) => self.kv_submit(&mut cmd, pf, pos0, g, nr, t),
                    None => self.gpu.run(&cmd),
                })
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
        pf.a = ordinary;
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
        let end = parts.last().unwrap();
        let nr = end.at + end.nr;
        let (first, last) = (layers.start == 0, layers.end == N_LAYER);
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
                r.phase("mtp");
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
                r.phase("embed");
                r.dispatch(&self.k.ple.embed, [8, p.n, 1], &args);
            }
            r.barrier();
        }
        for il in layers {
            r.rf_layer(il as i32);
            let l = &self.layers[il];
            if il == 1 && nr <= borrow::ple_cap(pf_batch()) {
                for &p in parts {
                    pf.a = base.part(p);
                    r.phase("residual");
                    self.pf_combine(r, pf, p.n, moe_out(p));
                    r.barrier();
                    r.phase("ple");
                    self.pf_ple(r, pf, pf.a.res, p.n, p.nr);
                    r.barrier();
                    r.phase("checkpoint");
                    self.save_ahead(r, pos0 + p.at + p.nr, Saved::Ple);
                }
                if r.rf_detail() {
                    rf::experts::batch_ids(r, pf, base.wide.ids, 0, nr);
                }
            }
            for &p in parts {
                pf.a = base.part(p);
                let a = pf.a;
                // layer 1 starts after the combine above, as in a single chunk
                let pending = (il > 1).then(|| moe_out(p));
                r.phase("mixer");
                self.pf_mixer(r, pf, &l.hc_attn, p.n, a.res, pending, a.inj[0]);
                r.barrier();
                match &l.mixer {
                    Mixer::Gdn(w, st) => self.pf_gdn(r, pf, w, *st, p.n, p.nr),
                    Mixer::Attn(w, c) => {
                        self.pf_attn(r, pf, w, c, p.n, p.nr, pos0 + p.at, il / 4);
                    }
                }
                r.barrier();
                // this layer's state stands at the end of the chunk until the next chunk's turn
                r.phase("checkpoint");
                self.save_ahead(r, pos0 + p.at + p.nr, Saved::Layer(il));
                let pending = Some(Combine {
                    out: a.out,
                    inj: a.inj[0],
                });
                pf.a = base.moe_part(p);
                r.phase("mixer");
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
            if il != 0 && r.rf_detail() {
                rf::experts::batch_ids(r, pf, base.wide.ids, il, nr);
            }
        }
        r.rf_layer(-1);
        if last {
            for &p in parts {
                pf.a = base.part(p);
                r.phase("residual");
                self.pf_combine(r, pf, p.n, moe_out(p));
            }
            if mtp {
                for &p in parts {
                    r.barrier();
                    pf.a = base.part(p);
                    r.phase("mtp");
                    self.pf_mtp(r, pf, p.n, p.nr, pf.a.res);
                    r.barrier();
                    r.phase("checkpoint");
                    self.save_ahead(r, pos0 + p.at + p.nr, Saved::Mtp);
                }
            }
            r.barrier();
            for &p in parts {
                if !mtp {
                    r.phase("checkpoint");
                    self.save_ahead(r, pos0 + p.at + p.nr, Saved::Mtp);
                }
                let row = base.part(p).res + u64::from(p.nr - 1) * 8192 * 4 - pf.buf.addr;
                r.phase("checkpoint");
                self.save_ahead(r, pos0 + p.at + p.nr, Saved::Hidden(&pf.buf, row));
            }
        }
    }
}
