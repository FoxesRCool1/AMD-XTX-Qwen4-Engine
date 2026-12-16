//! Where the system part of a prompt ends: the positions that get a chunk end and a kept checkpoint
//! ([`super::Session::set_headers`], TODO DC9 / TT1).

/// Consumed together before routing can switch or clear the live sequence.
#[derive(Default)]
pub(super) struct Incoming {
    pub headers: Option<Vec<usize>>,
    pub match_prefill: bool,
    pub side: Option<usize>,
}

impl super::Session {
    /// Where the system part of the next prompt ends: `marks` = the positions of its message starts
    /// that can be such a point, ascending — the server passes the prompt's second `<|im_start|>`
    /// (the template's own system block with the tool list ends there) and the first one that opens
    /// a turn other than `system`. A prompt chunk ends at each and its checkpoint is kept, so a new
    /// conversation, a compacted or a rewritten history on the same system part resumes behind it
    /// (TODO DC9, TT1). A mark closer than [`MIN`] tokens to the one before (or to the
    /// prompt's start) is left out: the chunk that would end there costs more than the tokens.
    pub fn set_headers(&mut self, marks: &[usize]) {
        self.next.headers = Some(points(marks, min()));
    }

    /// For the next text prompt, reuse only complete batches with the same
    /// boundaries as a fresh prefill. This can require re-reading the tail.
    pub fn match_prefill(&mut self) {
        self.next.match_prefill = true;
    }
}

/// A header position gets its chunk end and its checkpoint only this many tokens behind the one
/// before it (TODO TT1). The cut costs one more prefill chunk on the pass that first reads the header
/// (about 40–60 ms whatever its size); a resume behind it saves 1,024 tokens (0.2 s) or more. Without
/// the limit every prompt without tools ended its first chunk after the template's own 13-token system
/// block.
pub(super) const MIN: usize = 1024;

/// [`MIN`], or `CKPT_HEADER_MIN` (0 = the first mark alone, wherever it lies: DC9's rule).
pub(super) fn min() -> usize {
    static M: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *M.get_or_init(|| {
        std::env::var("CKPT_HEADER_MIN")
            .ok()
            .map_or(MIN, |v| v.parse().expect("CKPT_HEADER_MIN"))
    })
}

/// The header positions among `marks` (ascending): each at least `min` tokens behind the last one
/// taken, or behind the prompt's start. `min` = 0: the first mark alone.
pub(super) fn points(marks: &[usize], min: usize) -> Vec<usize> {
    if min == 0 {
        return marks.iter().copied().filter(|&m| m > 0).take(1).collect();
    }
    let mut v: Vec<usize> = Vec::new();
    for &m in marks {
        if m >= v.last().copied().unwrap_or(0) + min {
            v.push(m);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_points() {
        // a prompt of one user message, and one with a short system message: the template's own
        // system block is 13 tokens, no chunk ends there
        assert!(points(&[13, 13], MIN).is_empty());
        assert!(points(&[13, 24], MIN).is_empty());
        // Qwen Code: the tool list ends at 4,893, its system prompt at 8,194
        assert_eq!(points(&[4893, 8194], MIN), [4893, 8194]);
        // tools and no system message of the client: one point
        assert_eq!(points(&[4893, 4893], MIN), [4893]);
        // a short system message behind the tools: its end is not worth a second chunk
        assert_eq!(points(&[4893, 4950], MIN), [4893]);
        // a long system message without tools
        assert_eq!(points(&[13, 5013], MIN), [5013]);
        // DC9 as committed: the second message start, whatever its position
        assert_eq!(points(&[13, 5013], 0), [13]);
        assert!(points(&[], 0).is_empty());
        assert!(points(&[], MIN).is_empty());
    }
}
