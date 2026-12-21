use super::*;

impl<'w> Run<'w> {
    /// A spent thinking budget can start another generation on the same seat.
    pub(in crate::engine_worker) fn stage_done(
        &mut self,
        shop: &mut Shop<'w, '_, '_>,
        duo: &mut Duo,
        others: &[&Gen<'_>],
    ) -> gpu::Result<bool> {
        // SAFETY: `self.inputs` is alive
        let inp: &'w Inputs = unsafe { self.inputs.get() };
        let done = self.gen_.take().unwrap();
        let sess = self.cold.as_mut().unwrap_or(&mut *shop.sess);
        // The rotating worker has already focused the finishing job.
        let other = if shop.dec.seq_count() > 2 {
            None
        } else {
            others.first().copied()
        };
        let mut g = duo.finish(shop.dec, sess, done, other)?;
        let cancelled = || inp.cancel.load(std::sync::atomic::Ordering::Relaxed);
        match (self.first.take(), self.track.as_ref()) {
            (Some(first), _) => g = crate::budget::merge(first, g),
            // the first generation of a budgeted request (see `budget::run`)
            (None, Some(tr)) if tr.spent => {
                let forced = &inp.req.think_budget.as_ref().unwrap().forced;
                g.tokens.truncate(self.think.len());
                let sent = self.think.len() + forced.len();
                if !self.sink_stopped && sent < inp.req.max_tokens && !cancelled() {
                    g.tokens.extend_from_slice(forced);
                    if self.sink.as_mut().unwrap().tokens(forced) {
                        let mut p = inp.req.prompt.clone();
                        p.extend_from_slice(&self.think);
                        p.extend_from_slice(forced);
                        let held = Held::new(p);
                        // SAFETY: `held` goes into `self.second`, declared behind the generation
                        let prompt: &'w [u32] = unsafe { held.get() };
                        self.second = Some(held);
                        self.first = Some(g);
                        self.begin(shop, prompt, inp.req.max_tokens - sent, others)?;
                        return Ok(false);
                    }
                }
            }
            _ => {}
        }
        if !cancelled() && !g.cancelled && !self.sink_stopped && self.second.is_none() {
            snapshot::save(shop, &inp.req, &mut self.checkpoint)?;
        }
        self.report(shop, g, !others.is_empty());
        Ok(true)
    }
}
