//! Prompt chunks joined into expert batches ([`crate::decode::pf_batch`]).

use super::*;
use crate::decode::pf_max;
use crate::spec::session::checkpoint_ahead;
use std::ops::Range;

/// Strict prefix matching compares the underlying chunks, even if a single
/// submission handled several. A changed partial tail invalidates only that tail.
pub(super) fn remember(chunks: &mut Vec<Range<usize>>, pos: usize, end: usize) {
    let pf = pf_max() as usize;
    chunks.extend((pos..end).step_by(pf).map(|p| p..end.min(p + pf)));
}

fn join_limit(pf: usize, max: usize, cap: usize, images: bool, fork: bool) -> usize {
    if images || fork || cap <= pf {
        pf
    } else {
        max.min(cap)
    }
}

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
        let mut ch = self.ch;
        let call = self.join(dec, &mut ch, pos, n, cap, self.last_ck);
        self.ch = ch;
        for &at in &call.marks {
            if let Err(e) = checkpoint_ahead(dec, &mut self.st, at, self.spec, &self.keep) {
                dec.discard_ahead();
                return Err(e);
            }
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
    pub(super) fn stops(&self, pos: usize, last_ck: usize) -> bool {
        let every = self.cfg.ckpt_every;
        // A later append can reuse the last full chunk before a partial tail.
        let before_tail = self.match_prefill && self.ch.at(pos, &self.hdrs) == self.np - 1 - pos;
        self.plan.due(every, pos, last_ck, self.np)
            || (every > 0 && pos < self.np - 1 && (self.hdrs.contains(&pos) || before_tail))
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
        let (pf, max) = (
            pf_max() as usize,
            dec.prompt_batch_limit(
                pos,
                self.np - 1,
                self.private_side || self.st.swarm.is_some(),
            ),
        );
        let mut call = Call {
            n,
            marks: Vec::new(),
        };
        // A fork can pin a checkpoint before any next chunk. Keep its scheduling unchanged.
        let fork = self
            .st
            .swarm
            .as_ref()
            .is_some_and(|s| s.fork_at.is_some_and(|at| at >= pos));
        let max = join_limit(pf, max, cap, !self.cfg.images.is_empty(), fork);
        while call.n > 0 && call.n.is_multiple_of(pf) && call.n + pf <= max {
            let at = pos + call.n;
            // The side scheduler must see an editable tail at its exact header.
            if at >= self.np - 1 || self.hdrs.contains(&at) {
                break;
            }
            let m = self.prompt_chunk(at, cap);
            let fits = m >= ch.min(at, m) && dec.prefill_fits(pos as u32, (call.n + m) as u32);
            if !fits {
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_tails_preserve_the_logical_checkpoints() {
        let n = pf_max() as usize;
        let mut chunks = vec![0..13, 13..70];
        remember(&mut chunks, 70, 70 + 3 * n + 1);
        assert_eq!(
            &chunks[2..],
            &[
                70..70 + n,
                70 + n..70 + 2 * n,
                70 + 2 * n..70 + 3 * n,
                70 + 3 * n..71 + 3 * n
            ]
        );
        remember(&mut chunks, 71 + 3 * n, 71 + 3 * n);
        assert_eq!(chunks.len(), 6);
    }

    #[test]
    fn images_forks_and_waiting_generations_disable_joining() {
        let gate = |cap, images, fork| join_limit(2048, 8192, cap, images, fork);
        for cap in [64, 1024, 2048] {
            assert_eq!(gate(cap, false, false), 2048);
        }
        assert_eq!(gate(usize::MAX, true, false), 2048);
        assert_eq!(gate(usize::MAX, false, true), 2048);
        assert_eq!(gate(4096, false, false), 4096);
        assert_eq!(gate(usize::MAX, false, false), 8192);
    }
}
