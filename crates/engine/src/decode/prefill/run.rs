//! Recording and running a prefill chunk.

use super::*;

/// Debug: PF_LAYERS = number of trunk layers to run (the last combine still happens).
fn trunk_layers() -> usize {
    std::env::var("PF_LAYERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(N_LAYER)
}

impl<'g> Decoder<'g> {
    /// Adds a sublayer's output, weighted by its inject logits, to the residual of the chunk's `n` tokens.
    pub(super) fn pf_combine(&self, r: &mut Recorder<'g>, pf: &Prefill, n: u32, c: Combine) {
        r.dispatch(
            &pf.comb,
            [32, n, 1],
            &CombArgs {
                res: pf.a.res,
                outv: c.out,
                inj: c.inj,
            },
        )
    }

    pub(super) fn pf_hidden_before(&self, r: &mut Recorder<'g>, pf: &Prefill) {
        // the hidden row of the position before the chunk, before anything overwrites it
        let dst = pf.a.hc - pf.buf.addr;
        match self.h_src {
            HSrc::Zero => r.fill(&pf.buf, dst, 8192 * 4, 0),
            HSrc::Plain { .. } => {
                let sc = &self.scratch.buffer;
                r.copy(sc, self.res_final - sc.addr, &pf.buf, dst, 8192 * 4)
            }
            HSrc::Chunk { .. } => {
                let src = self.pf_last.1 + (self.pf_last.0 as u64 - 1) * 8192 * 4;
                r.copy(&pf.buf, src - pf.buf.addr, &pf.buf, dst, 8192 * 4)
            }
            _ => unreachable!("checked by prefill()"),
        }
    }

    /// Records the trunk for a chunk of `n` tokens at `pos0`, of which the first `nr` are real and the
    /// rest padding to a multiple of 64 (they are computed, but leave nothing behind: only the real
    /// tokens write cells, state, windows and histories, and nothing a real token reads depends on a
    /// later one). Returns the commands and the address of the residual `h_nextn` [n][8192].
    fn record_prefill(
        &self,
        pf: &mut Prefill,
        n: u32,
        nr: u32,
        pos0: u32,
        mtp: bool,
    ) -> Result<(Commands<'g>, u64)> {
        pf.stage_samples = pf.stage_samples.map(|_| 0);
        let a = &pf.a;
        let n_layers = trunk_layers();
        let mode = rf::selected(pos0, self.kv_hot())?;
        let mut r: Recorder<'g> = if self.kv_trace() {
            self.kv_recorder(pos0)?
        } else if let Some(detail) = mode {
            if self.timed || profile::enabled() || (detail && (pf.exact || n_layers < N_LAYER)) {
                return Err(gpu::Error::Missing(
                    "PF_RF conflicts with another timer or incomplete detail input".into(),
                ));
            }
            self.gpu.record_roofline(detail)?
        } else if profile::enabled() && !self.timed {
            self.gpu.record_sections()?
        } else if self.span && !self.timed {
            self.gpu.record_span()?
        } else {
            self.gpu.record(self.timed)?
        };
        let mut m = 0usize;
        let mut pending: Option<Combine> = None;
        if mtp {
            r.phase("mtp");
            self.pf_hidden_before(&mut r, pf);
            r.barrier();
        }
        r.phase("embed");
        r.dispatch(
            &self.k.ple.embed,
            [8, n, 1],
            &EmbedArgs {
                step: a.step,
                emb: self.ple.emb,
                res: a.res,
            },
        );
        r.barrier();
        if pf.img_on {
            pf.img.as_ref().unwrap().record_embed(&mut r, n, a.res);
            r.barrier();
        }
        for (il, l) in self.layers.iter().enumerate().take(n_layers) {
            r.rf_layer(il as i32);
            if il == 1 {
                r.phase("rest");
                self.pf_combine(&mut r, pf, n, pending.take().unwrap());
                r.barrier();
                r.phase("ple");
                self.pf_ple(&mut r, pf, a.res, n, nr);
                r.barrier();
                if r.rf_detail() {
                    rf::finish_first(&mut r, pf, nr);
                }
            }
            for side in 0..2 {
                let mw = if side == 0 { &l.hc_attn } else { &l.hc_ffn };
                r.phase("mixer");
                self.pf_mixer(&mut r, pf, mw, n, a.res, pending, a.inj[m % 2]);
                r.barrier();
                if side == 0 {
                    match &l.mixer {
                        Mixer::Gdn(w, st) => self.pf_gdn(&mut r, pf, w, *st, n, nr),
                        Mixer::Attn(w, c) => {
                            if self.pf_attn(&mut r, pf, w, c, n, nr, pos0, il / 4) {
                                pf.stage_samples = Some(il / 4 + 1);
                            }
                        }
                    }
                } else {
                    self.pf_moe(&mut r, pf, &l.moe, n, nr);
                    if r.rf_detail() {
                        rf::capture_ids(&mut r, pf, il, nr);
                    }
                }
                r.barrier();
                pending = Some(Combine {
                    out: a.out,
                    inj: a.inj[m % 2],
                });
                m += 1;
            }
        }
        // the final mixer's output (the LM head's input) is not needed: only its combine, which leaves
        // h_nextn of every token in the residual
        r.rf_layer(-1);
        r.phase("rest");
        self.pf_combine(&mut r, pf, n, pending.unwrap());
        if mtp {
            r.barrier();
            r.phase("mtp");
            self.pf_mtp(&mut r, pf, n, nr, a.res);
        }
        r.barrier_host();
        Ok((r.finish()?, a.res))
    }

    /// Prefill (TODO 7.1): decodes the prompt tokens `toks` (1 ..= [`pf_max`]) at positions `pos ..` in
    /// one chunk, or up to [`pf_batch`] of them in an expert batch (`batch.rs`); nothing is sampled. The chunk runs padded to a multiple of 64 tokens (the padding
    /// leaves no trace, but its positions must lie inside the context: [`Decoder::prefill_fits`]). `ples` = their gathered PLE embeddings (2048
    /// floats each). Afterwards the sequence state (attention caches, GDN states, conv windows, PLE
    /// history) stands after the last token, as after that many quiet steps, up to the f16 GEMM noise.
    ///
    /// `mtp`: also write the MTP cache cells of the chunk's positions, so that [`Decoder::draft`] can
    /// follow; needs [`Decoder::prefill_ready`]. Without it the MTP cache is left behind (plain decoding).
    pub fn prefill(
        &mut self,
        toks: &[u32],
        pos: u32,
        ples: &[f32],
        mtp: bool,
    ) -> Result<Option<gpu::Timings>> {
        self.prefill_cells(toks, pos, ples, mtp, &[])
    }

    /// [`Decoder::prefill`] of a chunk with image cells (TODO V6): `images` = (first column, embedding
    /// rows `[k][2048]`) for runs of columns whose token is `<|image_pad|>`; the rows stand in for the token
    /// embedding in the trunk and in the MTP input. Needs a decoder built with vision.
    pub fn prefill_cells(
        &mut self,
        toks: &[u32],
        pos: u32,
        ples: &[f32],
        mtp: bool,
        images: &[(usize, &[f32])],
    ) -> Result<Option<gpu::Timings>> {
        if gpu::window_prefill() {
            return Err(gpu::Error::Missing(
                "bulk prefill disabled, use text generation with quiet windows".into(),
            ));
        }
        self.restore_experts()?;
        let run = self.prefill_run(toks, pos, ples, mtp, images);
        if run.is_err() {
            self.discard_ahead();
        } else {
            self.ahead.clear();
        }
        run
    }

    fn prefill_run(
        &mut self,
        toks: &[u32],
        pos: u32,
        ples: &[f32],
        mtp: bool,
        images: &[(usize, &[f32])],
    ) -> Result<Option<gpu::Timings>> {
        assert!(
            images.is_empty() || self.vision(),
            "decoder built without vision"
        );
        assert!(
            !mtp || self.prefill_ready(pos),
            "MTP cache not level with position {pos}"
        );
        let nr = toks.len() as u32;
        assert!((1..=pf_batch()).contains(&nr), "chunk of {nr} tokens");
        let batch = nr > pf_max();
        assert!(
            !batch || images.is_empty() && self.pf_sel.is_none(),
            "a batch takes neither images nor the selection dump"
        );
        let n = nr.next_multiple_of(64);
        assert!(
            n <= EXACT_MAX || !std::env::var("PF_EXACT").is_ok_and(|v| v == "1"),
            "exact mode takes chunks of {EXACT_MAX}"
        );
        assert!(
            pos as u64 + n as u64 <= self.ctx as u64,
            "chunk beyond the context"
        );
        assert_eq!(ples.len(), toks.len() * 2048);
        assert_eq!(self.awaiting, 0, "accept() the last window first");
        let (t0, acc0) = (trace::mono(), self.trace);
        self.flush()?;
        let t_flush = trace::mono();
        if borrow::enabled(pf_batch()) && nr > 8192 && !self.sweeping() {
            return Err(gpu::Error::Missing(
                "wide call without a pinned workspace".into(),
            ));
        }
        self.tier_before(tier::TRUNK, pos, n)?;
        if mtp {
            self.tier_before(tier::MTP, pos, n)?;
        }
        let mut pf = match self.pf.take() {
            Some(p) => p,
            None => Box::new(Prefill::new(
                self.gpu,
                self.ctx,
                self.kv_hot().unwrap_or(0),
            )?),
        };
        pf.img_on = !images.is_empty();
        if pf.img_on {
            if pf.img.is_none() {
                match image::PfImg::new(self.gpu) {
                    Ok(img) => pf.img = Some(img),
                    Err(e) => {
                        self.pf = Some(pf);
                        return Err(e);
                    }
                }
            }
            pf.img.as_mut().unwrap().stage(n, images);
        }
        let upload = trace::rf_gather().then(trace::mono);
        pf.stage_text(toks, pos, n, ples);
        let t_rec = trace::mono();
        let mut clock = self.gpu.clock();
        let mut rec_s = 0.0;
        let run = if batch {
            self.run_batch(&mut pf, nr, pos, mtp, ples)
                .map(|(timing, res)| (timing, res, None))
        } else {
            let rec = self.record_prefill(&mut pf, n, nr, pos, mtp);
            (rec_s, clock) = (trace::mono() - t_rec, self.gpu.clock());
            rec.and_then(|(mut cmd, res)| {
                let t = if self.kv_trace() {
                    self.kv_submit(&mut cmd, &pf, pos, 0, nr, t_rec)?
                } else {
                    self.gpu.run(&cmd)?
                };
                Ok((t, res, cmd.take_roofline()))
            })
        };
        self.pf = Some(pf);
        if trace::on() {
            let (c, a) = (self.gpu.clock() - clock, self.trace);
            let form = match self.kv_hot() {
                None => "plain",
                Some(_) if self.k.attn.shallow() => "shallow",
                Some(_) => "ring",
            };
            let mut f = format!(
                "pos={pos} n={nr} pad={n} form={form} mtp={} flush={:.2} tier={:.2} refill={} mirror={} \
                 flip={:.2} rec={:.2} submit={:.2} wait={:.2}",
                mtp as u8,
                (t_flush - t0) * 1e3,
                (a.tier_s - acc0.tier_s) * 1e3,
                a.refill - acc0.refill,
                a.mirror - acc0.mirror,
                (a.flip_s - acc0.flip_s) * 1e3,
                rec_s * 1e3,
                c.submit_s * 1e3,
                c.wait_s * 1e3,
            );
            if run.is_ok() {
                self.trace_stage(&mut f)?;
            }
            trace::emit("chunk", t0, &f, (trace::mono() - t0 - c.wait_s) * 1e3);
        }
        let (t, res, rf) = run?;
        if stage_stats::enabled() {
            self.emit_stage_stats(pos, nr)?;
        }
        if profile::enabled()
            && let Some(timing) = &t
        {
            profile::emit(timing, pos, nr);
        }
        if let (Some(rf), Some(timing)) = (rf.as_deref(), t.as_ref()) {
            let stamps = (self.gpu.clock() - clock).stamps_s;
            self.rf_emit(pos, nr, rf, timing, stamps, t_rec - upload.unwrap_or(t_rec))?;
        }
        self.pf_last = (nr, res);
        if mtp {
            self.mtp_pos = pos + nr;
            self.h_src = HSrc::Chunk { next: pos + nr };
        } else {
            self.h_src = HSrc::Lost;
        }
        Ok(t)
    }

    /// Whether a chunk of `n` tokens at `pos` fits: its padding to 64 tokens must end inside the context.
    pub fn prefill_fits(&self, pos: u32, n: u32) -> bool {
        !gpu::window_prefill()
            && (1..=pf_batch()).contains(&n)
            && (n <= pf_max() || self.pf_sel.is_none())
            && pos as u64 + n.next_multiple_of(64) as u64 <= self.ctx as u64
    }

    /// Whether a chunk with MTP cells can start at `pos`: the hidden row of `pos - 1` is at hand (empty
    /// sequence, a plain step or a chunk came last) and the MTP cache holds exactly the cells before `pos`.
    pub fn prefill_ready(&self, pos: u32) -> bool {
        self.awaiting == 0
            && self.commit == 0
            && self.step_first != Some(pos)
            && self.mtp_pos == pos
            && match self.h_src {
                HSrc::Zero => pos == 0,
                HSrc::Plain { next } | HSrc::Chunk { next } => next == pos,
                _ => false,
            }
    }

    /// Reads `h_nextn` [8192] of token `col` of the last prefill chunk.
    pub fn prefill_residual(&self, col: u32) -> Result<Vec<f32>> {
        let pf = self.pf.as_ref().expect("no prefill yet");
        assert!(col < self.pf_last.0);
        let mut b = vec![0u8; 8192 * 4];
        self.gpu.download(
            &pf.buf,
            self.pf_last.1 + col as u64 * 8192 * 4 - pf.buf.addr,
            &mut b,
        )?;
        Ok(b.chunks_exact(4)
            .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
            .collect())
    }

    /// Allocates the prefill scratch before the first chunk: a server's VRAM use is then fixed once it is loaded, and a card without room for
    /// it fails the load (`OutOfBudget`) instead of the first long prompt.
    pub fn prefill_alloc(&mut self) -> Result<()> {
        if gpu::window_prefill() {
            return Err(gpu::Error::Missing(
                "bulk prefill disabled, use text generation with quiet windows".into(),
            ));
        }
        if self.pf.is_none() {
            self.pf = Some(Box::new(Prefill::new(
                self.gpu,
                self.ctx,
                self.kv_hot().unwrap_or(0),
            )?));
        }
        Ok(())
    }
}
