//! Debug copies of selected blocks.
use super::*;

impl Decoder<'_> {
    /// Debug (TODO DC1): from now on every prefill chunk also copies each round's selected blocks of
    /// the 10 trunk attention layers into host memory ([`Decoder::pf_sel`]); `false` frees the buffer.
    /// A copy and a barrier per round and layer: not for timing.
    pub fn set_pf_sel_dump(&mut self, on: bool) -> Result<()> {
        match (on, self.pf_sel.take()) {
            (true, None) => self.pf_sel = Some(self.gpu.buffer(Heap::Host, sel_dump_at(10, 0))?),
            (true, Some(b)) => self.pf_sel = Some(b),
            (false, Some(b)) => self.gpu.free(b),
            (false, None) => {}
        }
        Ok(())
    }

    /// The selections of the last prefill chunk ([`Decoder::set_pf_sel_dump`] before it): per real
    /// token, per trunk attention layer, the selected blocks as top-k left them (all visible blocks when
    /// there are at most [`TOP_BLOCKS`]); the open block's tail cells are not in it.
    pub fn pf_sel(&self) -> Result<Vec<[Vec<u32>; 10]>> {
        let buf = self.pf_sel.as_ref().expect("selection dump not enabled");
        let mut b = vec![0u8; buf.size as usize];
        self.gpu.download(buf, 0, &mut b)?;
        let word = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        Ok((0..self.pf_last.0 as usize)
            .map(|c| {
                std::array::from_fn(|ia| {
                    let at = sel_dump_at(ia, c / ATT_ROUND as usize) as usize
                        + c % ATT_ROUND as usize * SEL_COL_BYTES as usize;
                    let n = word(at + 4 * TOP_BLOCKS as usize) as usize;
                    assert!(n <= TOP_BLOCKS as usize, "{n} selected blocks");
                    (0..n).map(|i| word(at + 4 * i)).collect()
                })
            })
            .collect())
    }
}

impl<'g> Decoder<'g> {
    /// Indexer scores and top-k of attention round `b` (64 columns) into `sel`; the debug copy of them.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pf_select(
        &self,
        r: &mut Recorder<'g>,
        pf: &Prefill,
        s: &AttnS,
        cache: &AttnCache,
        b: u32,
        nr: u32,
        pos0: u32,
        ia: usize,
        sel: u64,
    ) {
        let cols = ATT_ROUND.min(nr - b * ATT_ROUND);
        let c0 = (b * ATT_ROUND) as u64;
        let rstep = pf.a.rounds + 16 * b as u64;
        let blocks = cache.ctx / 4;
        let pooled = self
            .sweep_index(ia)
            .map_or(cache.pooled(), |(b, o)| b.addr + o);
        // complete blocks at the round's last position
        let nv = (pos0 + b * ATT_ROUND + cols) / 4;
        r.section("dc3_start");
        r.phase("score");
        if let Some(split) = pf.score_mm {
            self.k.attn.record_score_mm(
                r,
                rstep,
                s.iq + c0 * 512 * 4,
                pooled,
                s.score,
                blocks,
                nv,
                cols,
                split,
            );
        } else {
            r.dispatch(
                &self.k.attn.score,
                [nv.div_ceil(64).max(1), cols, 1],
                &ScoreArgs {
                    step: rstep,
                    iq: s.iq + c0 * 512 * 4,
                    pooled,
                    score: s.score,
                    scale: 1.0 / (128f32).sqrt(),
                    stride: blocks,
                },
            );
        }
        r.section("dc3_score");
        r.barrier();
        r.section("dc3_start");
        r.phase("topk");
        let nsel = sel + TOP_BLOCKS as u64 * 4;
        self.k
            .attn
            .record_topk_tier(r, rstep, s.score, sel, nsel, blocks, cols);
        r.section("dc3_topk");
        r.barrier();
        #[cfg(feature = "qsa-trace")]
        if let Some(d) = &self.qsa {
            d.copy(
                r,
                self.family_owner(pf),
                ia,
                Some(pos0 + c0 as u32),
                cols,
                s.q + c0 * 4096 * 4,
                s.score,
                sel,
            );
        }
        if let Some(dump) = &self.pf_sel {
            let at = sel_dump_at(ia, b as usize);
            r.copy(
                self.family_owner(pf),
                sel - self.family_owner(pf).addr,
                dump,
                at,
                cols as u64 * SEL_COL_BYTES,
            );
            r.relabel("sel_dump");
            r.barrier();
        }
    }
}
