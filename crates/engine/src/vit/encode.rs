//! Staging an image and running the tower over it.

use super::*;

impl Vit {
    /// The host's share of an image: pixels, patch bias + position rows, RoPE table into `io`.
    fn stage(&mut self, px: &Pixels) -> (u32, u32) {
        let c = &self.cfg;
        let (pw, ph) = (px.w / c.patch, px.h / c.patch);
        let n = pw * ph;
        let d = c.width;
        floats(&mut self.io, self.lay.px, px.data.len()).copy_from_slice(&px.data);
        let pos = PosTable {
            table: &self.pos_table,
            side: c.pos_side,
            d,
            pw,
            ph,
        };
        let bias = &self.patch_bias;
        floats(&mut self.io, self.lay.add, n * d)
            .par_chunks_mut(d)
            .enumerate()
            .for_each(|(t, row)| {
                let (y, x) = patch_yx(t, pw);
                row.copy_from_slice(bias);
                pos.add(y, x, row);
            });
        let pairs = c.head_dim / 2;
        floats(&mut self.io, self.lay.rope, n * 2 * pairs)
            .par_chunks_mut(2 * pairs)
            .enumerate()
            .for_each(|(t, row)| {
                let (y, x) = patch_yx(t, pw);
                for (o, (cs, sn)) in row.chunks_exact_mut(2).zip(rope_2d(y, x, pairs)) {
                    o.copy_from_slice(&[cs, sn]);
                }
            });
        (n as u32, pw as u32)
    }

    /// Encodes one preprocessed image: `[nx · ny][proj]` embeddings, row-major over the grid. With `timed`,
    /// also the GPU time per kernel (timestamps serialise the dispatches: for profiles, not for totals).
    pub fn encode(
        &mut self,
        gpu: &Gpu,
        px: &Pixels,
        timed: bool,
    ) -> Result<(Vec<f32>, Option<Timings>)> {
        let work = self
            .work
            .take()
            .expect("tower built without scratch: encode_in");
        let r = self.encode_in(gpu, px, timed, &work);
        self.work = Some(work);
        r
    }

    /// [`Vit::encode`] in the scratch `work` (its first [`Vit::scratch_bytes`] bytes are overwritten).
    pub fn encode_in(
        &mut self,
        gpu: &Gpu,
        px: &Pixels,
        timed: bool,
        work: &Buffer,
    ) -> Result<(Vec<f32>, Option<Timings>)> {
        assert!(
            px.grid.tokens() <= self.max_tokens,
            "image of {} tokens, tower built for {}",
            px.grid.tokens(),
            self.max_tokens
        );
        assert_eq!(
            (px.w % self.cfg.align(), px.h % self.cfg.align()),
            (0, 0),
            "image size"
        );
        assert!(
            work.size >= self.lay.work && work.heap == Heap::Device,
            "scratch too small"
        );
        let (n, pw) = self.stage(px);
        debug_assert!(x_bytes(n, FF) <= self.lay.qkv - self.lay.t);
        self.wa = work.addr;
        let mut r = gpu.record(timed)?;
        self.record(&mut r, n, pw, work);
        let cmds = r.finish()?;
        let t = gpu.run(&cmds)?;
        let len = (n / 4) as usize * self.cfg.proj;
        Ok((floats(&mut self.io, self.lay.emb, len).to_vec(), t))
    }
}
