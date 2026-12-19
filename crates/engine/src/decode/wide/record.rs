use super::*;

impl Decoder<'_> {
    fn tile_store(&self, layer: usize, tile: usize) -> GdnStore {
        if tile == 0 {
            self.gdn_stores[layer].unwrap()
        } else {
            self.wide.as_ref().unwrap().layout.stores[tile - 1][layer].unwrap()
        }
    }

    fn tile_ple(&self, tile: usize) -> u64 {
        if tile == 0 {
            self.ple_store
        } else {
            self.wide.as_ref().unwrap().layout.ple[tile - 1]
        }
    }

    // Only the last unfinished four-key group can be read again after a
    // rejection. An eight-entry ring covers that group plus one W4 tile,
    // but a later tile could overwrite it. Save the ring after each tile.
    fn tile_ring(&self, r: &mut Recorder<'_>, index: usize, tile: usize, save: bool) {
        let w = self.wide.as_ref().unwrap();
        let cache = &self.caches[index];
        let at = w.layout.rings[tile] - w.buf.addr + index as u64 * RAW;
        let ring = self.cache_layout().ring();
        if save {
            r.copy(cache, ring, &w.buf, at, RAW);
        } else {
            r.copy(&w.buf, at, cache, ring, RAW);
        }
    }
}

impl<'g> Decoder<'g> {
    /// Each layer runs on the same weights across all tiles. GDN and PLE
    /// advance a temporary copy only. Tile zero uses the normal commit
    /// stores, so accepting 0..=4 columns needs no special handling.
    pub(super) fn record_wide(&self, n: usize) -> Result<Commands<'g>> {
        let wide = self.wide.as_ref().unwrap();
        let (k, s, w) = (&self.k, &self.ws, &wide.layout);
        let mut r = if self.span && !self.timed {
            self.gpu.record_span()?
        } else {
            self.gpu.record(self.timed)?
        };
        let res = [s.logits, s.logits + MAX_VERIFY_COLS as u64 * ROW];
        let sh = w.shadow - wide.buf.addr;
        let tile_step = |tile: usize| wide.step.addr + 16 * tile as u64;
        k.ple.record_embed_cols(
            &mut r,
            &self.ple,
            self.step.addr + STEP_WIN_TOK - 4,
            res[0],
            n as u32,
        );
        r.barrier();
        for (il, layer) in self.layers.iter().enumerate() {
            if il == 1 {
                for col in 0..n as u64 {
                    k.hc.record_combine(
                        &mut r,
                        res[0] + col * ROW,
                        w.out + col * 8192,
                        w.inj[1] + col * 16,
                    );
                }
                let sc = &self.scratch.buffer;
                r.copy(sc, self.ple_win - sc.addr, &wide.buf, sh, WIN_BYTES);
                r.barrier();
                for (tile, (first, count)) in tiles(n).enumerate() {
                    let step = tile_step(tile);
                    let store = self.tile_ple(tile);
                    if tile > 0 {
                        let src = if tile == 1 {
                            &self.wscratch.buffer
                        } else {
                            &wide.buf
                        };
                        r.copy(
                            src,
                            self.tile_ple(tile - 1) - src.addr,
                            &wide.buf,
                            store - wide.buf.addr,
                            STORE_BYTES,
                        );
                        r.barrier();
                    }
                    k.ple.record_ple_window(
                        &mut r,
                        &k.mv,
                        &self.ple,
                        &s.ple,
                        self.eps,
                        step,
                        wide.step.addr + PLE + first as u64 * 8192,
                        w.shadow,
                        store,
                        res[0] + first as u64 * ROW,
                        count as u32,
                    );
                    r.barrier();
                }
            }
            for side in 0..2 {
                let mixer = if side == 0 {
                    &layer.hc_attn
                } else {
                    &layer.hc_ffn
                };
                for (first, count) in tiles(n) {
                    let c = first as u64;
                    let combine = (side == 1 || il > 1).then_some(Combine {
                        out: w.out + c * 8192,
                        inj: w.inj[1 - side] + c * 16,
                    });
                    k.hcf.record_cols(
                        &mut r,
                        mixer,
                        &s.hcf,
                        self.eps,
                        res[side] + c * ROW,
                        combine,
                        res[1 - side] + c * ROW,
                        w.mixed + c * 8192,
                        w.inj[side] + c * 16,
                        count as u32,
                    );
                    r.barrier();
                }
                if side == 0
                    && let Mixer::Gdn(_, state) = &layer.mixer
                {
                    let src = &self.states.buffer;
                    r.copy(src, *state - src.addr, &wide.buf, sh, GdnState::BYTES);
                    r.barrier();
                }
                for (tile, (first, count)) in tiles(n).enumerate() {
                    let (x, y) = (w.mixed + first as u64 * 8192, w.out + first as u64 * 8192);
                    let cols = count as u32;
                    let step = tile_step(tile);
                    if side == 1 {
                        k.moe.record_parts(
                            &mut r, &k.mv, &layer.moe, &s.moe, x, y, cols, true, true,
                        );
                    } else {
                        match &layer.mixer {
                            Mixer::Gdn(g, _) => {
                                let store = self.tile_store(il, tile);
                                if tile > 0 {
                                    let src = if tile == 1 {
                                        &self.wscratch.buffer
                                    } else {
                                        &wide.buf
                                    };
                                    let prev = self.tile_store(il, tile - 1);
                                    for ((from, to), bytes) in [
                                        (prev.raw, store.raw),
                                        (prev.qkv, store.qkv),
                                        (prev.ba, store.ba),
                                    ]
                                    .into_iter()
                                    .zip(GdnStore::BYTES)
                                    {
                                        r.copy(
                                            src,
                                            from - src.addr,
                                            &wide.buf,
                                            to - wide.buf.addr,
                                            bytes,
                                        );
                                    }
                                    r.barrier();
                                }
                                k.gdn.record_window(
                                    &mut r, &k.mv, g, &s.gdn, self.eps, w.shadow, &store, step, x,
                                    y, cols,
                                );
                            }
                            Mixer::Attn(a, cache) => {
                                k.attn.record_cols(
                                    &mut r,
                                    &k.mv,
                                    a,
                                    &s.attn,
                                    cache,
                                    self.eps,
                                    self.rope_base,
                                    step,
                                    x,
                                    y,
                                    cols,
                                );
                                r.barrier();
                                self.tile_ring(&mut r, il / 4, tile, true);
                            }
                        }
                    }
                    r.barrier();
                }
            }
        }
        // Leave the ring in its normal W4 state. A longer accepted prefix
        // selects its own saved ring in record_wide_commit.
        for index in 0..N_LAYER / 4 {
            self.tile_ring(&mut r, index, 0, false);
        }
        for (first, count) in tiles(n) {
            let c = first as u64;
            k.hcf.record_cols(
                &mut r,
                &self.head.mixer,
                &s.hcf,
                self.eps,
                res[0] + c * ROW,
                Some(Combine {
                    out: w.out + c * 8192,
                    inj: w.inj[1] + c * 16,
                }),
                res[1] + c * ROW,
                w.mixed + c * 8192,
                0,
                count as u32,
            );
            r.barrier();
        }
        k.mv.record_batch(
            &mut r,
            self.head.ty,
            self.head.w,
            2048,
            N_VOCAB,
            w.mixed,
            w.logits,
            &Batch::cols(n as u32, 2048, N_VOCAB),
        );
        r.barrier();
        k.smp.record_cols(
            &mut r,
            w.logits,
            N_VOCAB,
            w.cand,
            wide.step.addr + PARAMS,
            STEP_WIN_PARAMS_STRIDE,
            wide.step.addr + OUT,
            STEP_WIN_OUT_STRIDE,
            n as u32,
        );
        r.barrier_host();
        r.finish()
    }

    /// The last tile count is read at replay time, so two recordings
    /// cover every accepted prefix longer than four columns.
    pub(super) fn record_wide_commit(&self, n: usize) -> Result<Commands<'g>> {
        let wide = self.wide.as_ref().unwrap();
        let mut r = self.gpu.record(false)?;
        let last = (n - 1) / MAX_COLS;
        for index in 0..N_LAYER / 4 {
            self.tile_ring(&mut r, index, last, false);
        }
        for tile in 0..=last {
            let step = wide.step.addr + tile as u64 * 16;
            for (il, layer) in self.layers.iter().enumerate() {
                if let Mixer::Gdn(w, st) = &layer.mixer {
                    self.k.gdn.record_commit(
                        &mut r,
                        w,
                        &self.ws.gdn,
                        self.eps,
                        *st,
                        &self.tile_store(il, tile),
                        step,
                    );
                }
            }
            self.k.ple.record_commit(
                &mut r,
                &self.ple,
                &self.ws.ple,
                step,
                self.ple_win,
                self.tile_ple(tile),
            );
            r.barrier();
        }
        r.finish()
    }
}
