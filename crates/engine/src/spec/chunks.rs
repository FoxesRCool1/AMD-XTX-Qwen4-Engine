//! Prefill chunks of a prompt: their sizes, and how far they reach near the context's end.

use crate::decode::pf_max;
use std::ops::Range;

/// Text chunks below this many cells are left to quiet windows and steps. A chunk of 16 … 60 cells
/// costs about 45 ms whatever its size (it reads nearly every routed expert), a quiet window about
/// 2.2 ms per token. Measured through the endpoint at 65K and 250K (TODO TT3; an append of n new
/// tokens is a chunk of n − 2 cells behind one quiet step): from 24 cells on the chunk wins — 26 … 38
/// new tokens take 62 … 94 ms to the first token through windows and 50 … 58 ms as a chunk — at 20
/// cells both cost the same, at 16 the chunk loses 10 ms. 40 until 2026-12-11, from a build whose
/// chunks had 74 ms of fixed cost (TODO 7.7).
pub(super) const CHUNK_MIN: usize = 24;

/// [`CHUNK_MIN`], or `PF_CHUNK_MIN` (1 … 64; a test switch, TODO TT3).
pub(super) fn chunk_min() -> usize {
    static M: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *M.get_or_init(|| {
        let n = std::env::var("PF_CHUNK_MIN")
            .ok()
            .map_or(CHUNK_MIN, |v| v.parse().expect("PF_CHUNK_MIN"));
        assert!((1..=64).contains(&n), "PF_CHUNK_MIN = {n}");
        n
    })
}

/// The chunks of a prompt of `np` tokens in a context of `ctx` cells, at most `pf` cells each.
#[derive(Clone, Copy)]
pub(super) struct Chunks {
    np: usize,
    pf: usize,
    ctx: usize,
    half_end: Option<usize>,
}

impl Chunks {
    pub(super) fn new(np: usize, ctx: usize) -> Chunks {
        Chunks {
            np,
            pf: pf_max() as usize,
            ctx,
            half_end: None,
        }
    }

    /// Cells of the chunk at `pos` ([`len`]).
    pub(super) fn at(&self, pos: usize, headers: &[usize]) -> usize {
        let to_header = headers
            .iter()
            .find(|&&h| h > pos)
            .map_or(usize::MAX, |&h| h - pos);
        len(pos, self.np, self.pf, self.ctx).min(to_header)
    }

    /// The fewest cells for which the chunk of `n` cells at `pos` goes through prefill: [`CHUNK_MIN`]
    /// — but a cut chunk whatever its size: it ends where the next one must start.
    pub(super) fn min(&self, pos: usize, n: usize) -> usize {
        let whole = (self.np - 1).saturating_sub(pos).min(self.pf);
        if n < whole || self.half_end == Some(pos) {
            1
        } else {
            chunk_min()
        }
    }

    /// On a small scratch allocation, a short tail following the first half
    /// of a logical 2048 chunk must still use prefill arithmetic.
    pub(super) fn served(&mut self, pos: usize, n: usize) {
        self.half_end = if self.pf == 1024 && n == 1024 && self.half_end != Some(pos) {
            Some(pos + n)
        } else {
            None
        };
    }

    /// How far chunks reach from `start` ([`end`]).
    pub(super) fn end(&self, start: usize) -> usize {
        end(start, self.np, self.pf, self.ctx)
    }
}

/// TR10. A token match alone does not make a prefill checkpoint interchangeable
/// with a cold start. Even the last, partial batch can differ when extended.
pub(super) struct Cold<'a> {
    pub chunks: Chunks,
    pub headers: &'a [usize],
}

impl Cold<'_> {
    /// End of the last identical, complete batch. Stop at any gap (quiet
    /// steps or generated tokens), changed header, or differently sized batch.
    pub(super) fn limit(&self, same: usize, stored: &[Range<usize>]) -> usize {
        let mut ch = self.chunks;
        let mut pos = 0;
        for batch in stored {
            if batch.start != pos || batch.end > same {
                break;
            }
            let n = ch.at(pos, self.headers);
            if batch.len() != n || n < ch.min(pos, n) || !fits(pos, n, ch.ctx) {
                break;
            }
            ch.served(pos, n);
            pos += n;
        }
        pos
    }
}

/// Whether a prefill chunk of `n` cells at `pos` fits a context of `ctx` cells: it is padded to 64
/// tokens and the padding must end inside the context (`Decoder::prefill_fits` without the size
/// limit).
fn fits(pos: usize, n: usize, ctx: usize) -> bool {
    n > 0 && pos + n.next_multiple_of(64) <= ctx
}

/// Cells of the chunk at `pos` of a prompt of `np` tokens: everything up to the last prompt token,
/// at most `pf` (a multiple of 64). Every later chunk then starts at `pos` modulo 64 and the last one
/// is padded to the same; where that padding would end beyond the context (a start that is no
/// multiple of 64 — a warm resume — and a prompt that ends near the context's end), the chunk is cut
/// at a multiple of 64 instead, from where everything fits.
fn len(pos: usize, np: usize, pf: usize, ctx: usize) -> usize {
    let n = (np - 1).saturating_sub(pos).min(pf);
    let last_end = np - 1 + (pos + 64 - (np - 1) % 64) % 64;
    match n.checked_sub((pos + n) % 64) {
        Some(cut) if cut > 0 && last_end > ctx => cut,
        _ => n,
    }
}

/// How far chunks reach from `start`: `np - 1`, or the cell from which none fits — fewer cells left
/// than reach the next multiple of 64, all of them in the context's last 63. Image cells go through
/// chunks only, so one behind that point cannot be decoded from this start.
fn end(start: usize, np: usize, pf: usize, ctx: usize) -> usize {
    let mut pos = start;
    while pos < np - 1 && fits(pos, len(pos, np, pf, ctx), ctx) {
        pos += len(pos, np, pf, ctx);
    }
    pos
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuse_stops_before_a_changed_batch_even_if_tokens_match() {
        let chunks = Chunks {
            np: 2641,
            pf: 1024,
            ctx: 65536,
            half_end: None,
        };
        let plan = Cold {
            chunks,
            headers: &[1300],
        };
        let full = [0..1024, 1024..1300, 1300..2324, 2324..2640];
        assert_eq!(plan.limit(2640, &full), 2640);
        assert_eq!(plan.limit(1900, &full), 1300);
        assert_eq!(plan.limit(2640, &[]), 0);
        let no_header = Cold {
            chunks,
            headers: &[],
        };
        assert_eq!(no_header.limit(2640, &full), 1024);
        // A shorter last batch cannot be extended in place. A later
        // matching end cannot repair an earlier split or a decode gap.
        for tail in [vec![2324..2600, 2600..2640], vec![2325..2600, 2600..2640]] {
            let mut stored = full[..3].to_vec();
            stored.extend(tail);
            assert_eq!(plan.limit(2640, &stored), 2324);
        }
    }

    #[test]
    fn reuse_preserves_small_scratch_tail_arithmetic() {
        let plan = |np| Cold {
            chunks: Chunks {
                np,
                pf: 1024,
                ctx: 65536,
                half_end: None,
            },
            headers: &[],
        };
        let tail = chunk_min().saturating_sub(1);
        if tail == 0 {
            return;
        }
        let end = 1024 + tail;
        assert_eq!(plan(end + 1).limit(end, &[0..1024, 1024..end]), end);
        let end = 2048 + tail;
        assert_eq!(
            plan(end + 1).limit(end, &[0..1024, 1024..2048, 2048..end]),
            2048
        );
    }

    #[test]
    fn small_scratch_keeps_short_tail_on_prefill() {
        for tail in 1..24 {
            let mut ch = Chunks {
                np: 1024 + tail + 1,
                pf: 1024,
                ctx: 65536,
                half_end: None,
            };
            ch.served(0, 1024);
            assert_eq!(ch.min(1024, tail), 1);
            ch.served(1024, 1024);
            assert_eq!(ch.min(2048, tail), chunk_min());
        }
    }

    /// Chunks near the context's end (a warm resume starts anywhere): every chunk taken fits, and
    /// only a rest inside the context's last 63 cells is left to windows and steps.
    #[test]
    fn chunks_near_the_limit() {
        let (ctx, pf) = (4096, 1024);
        for np in [ctx - 200, ctx - 65, ctx - 64, ctx - 63, ctx - 1, ctx] {
            for start in (0..np - 1).filter(|s| s % 64 < 3 || s % 64 > 61 || s % 7 == 0) {
                let mut pos = start;
                while pos < np - 1 {
                    let n = len(pos, np, pf, ctx);
                    assert!((1..=pf).contains(&n) && pos + n < np);
                    if !fits(pos, n, ctx) {
                        break;
                    }
                    pos += n;
                }
                assert_eq!(pos, end(start, np, pf, ctx));
                // what no chunk takes: a start inside the context's last block
                assert!(pos == np - 1 || start > ctx - 64, "{start} {np}");
                // from a multiple of 64 everything goes through chunks, uncut
                if start % 64 == 0 {
                    assert_eq!(pos, np - 1);
                    assert_eq!(len(start, np, pf, ctx), (np - 1 - start).min(pf));
                }
            }
        }
        // the audit's case: 30 cells left from a start whose padding passes the end
        assert!(!fits(4096 - 42, 30, 4096));
        assert_eq!(end(4096 - 42, 4096 - 11, 1024, 4096), 4096 - 42);
        // further back the chunk is cut at a multiple of 64 and the rest fits
        assert_eq!(len(3900, 4095, 1024, 4096), 132);
        assert_eq!(end(3900, 4095, 1024, 4096), 4094);
        // a prompt that ends well inside the context: never cut
        assert_eq!(len(3900, 4000, 1024, 4096), 99);
    }
}
