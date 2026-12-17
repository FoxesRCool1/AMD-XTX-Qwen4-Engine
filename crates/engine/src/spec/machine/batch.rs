//! Prompt chunks joined into expert batches ([`crate::decode::pf_batch`]).

use super::*;
use crate::decode::{pf_batch, pf_max};
use crate::spec::session::checkpoint_ahead;

/// A prefill call: its cells, and the chunk ends inside it where a checkpoint is due.
struct Call {
    n: usize,
    marks: Vec<usize>,
}

impl Gen<'_> {
    /// Joins the chunks that follow the one of `n` cells at `pos` to it and reserves the checkpoints
    /// that fall between them. Returns the cells of the call, and the call expected after it as
    /// (position, cells).
    pub(super) fn batches(
        &mut self,
        dec: &mut Decoder,
        pos: usize,
        n: usize,
        cap: usize,
    ) -> Result<(usize, (usize, usize))> {
        let mut ch = self.ch.clone();
        let call = self.join(dec, &mut ch, pos, n, cap, self.last_ck);
        self.ch = ch.clone();
        for &at in &call.marks {
            checkpoint_ahead(dec, &mut self.st, at, self.spec, &self.keep)?;
            self.last_ck = at;
        }
        let at = pos + call.n;
        let last_ck = if self.stops(at, self.last_ck) {
            at
        } else {
            self.last_ck
        };
        let next = self.prompt_chunk(at, cap);
        let next = self.join(dec, &mut ch, at, next, cap, last_ck).n;
        Ok((call.n, (at, next)))
    }

    /// Whether a state checkpoint is taken where the prompt stands at `pos`.
    fn stops(&self, pos: usize, last_ck: usize) -> bool {
        self.plan.due(self.cfg.ckpt_every, pos, last_ck, self.np) || self.hdrs.contains(&pos)
    }

    /// The call at `pos` whose first chunk has `n` cells. Its chunks are those that would run one by one;
    /// `cap` (another generation waits, [`Duo`]) of a chunk or less = no joining.
    fn join(
        &self,
        dec: &Decoder,
        ch: &mut Chunks,
        pos: usize,
        n: usize,
        cap: usize,
        mut last_ck: usize,
    ) -> Call {
        ch.served(pos, n);
        let (pf, max) = (pf_max() as usize, pf_batch() as usize);
        let mut call = Call {
            n,
            marks: Vec::new(),
        };
        while cap > pf && call.n > 0 && call.n.is_multiple_of(pf) && call.n + pf <= max {
            let at = pos + call.n;
            if at >= self.np - 1 {
                break;
            }
            let m = self.prompt_chunk(at, cap);
            let fits = m >= ch.min(at, m) && dec.prefill_fits(at as u32, m as u32);
            if !fits || self.plan.has_images(pos, call.n + m) {
                break;
            }
            if self.stops(at, last_ck) {
                call.marks.push(at);
                last_ck = at;
            }
            ch.served(at, m);
            call.n += m;
        }
        call
    }
}
