//! DraftBridge. An MTP draft can complete a suffix that was too short to match
//! before drafting. Look it up without feeding any unverified token to the index.

use super::{KMAX, KMIN, Proposal, SuffixIndex, hash};

impl SuffixIndex {
    /// Return only the extra tokens after `mtp`. `cap` is the maximum total
    /// number of drafts, after accounting for the verify width, remaining
    /// output and context. A match must include committed history.
    ///
    /// The gram maps settle misses. For a hit, check earlier occurrences of
    /// the same gram too. This can read the entire prefix, but needs no
    /// separate history or rollback log. Only the common continuation is safe
    /// to propose. As with ordinary drafts, the trunk verifies every token.
    pub fn bridge(&mut self, mtp: &[u32], min_k: usize, cap: usize) -> Option<Proposal> {
        let n = self.len();
        if mtp.is_empty() || mtp.len() >= cap || mtp.len() >= KMAX {
            return None;
        }
        let min_k = min_k.max(KMIN).max(mtp.len() + 1);
        let max_k = KMAX.min(n.saturating_sub(1));
        if min_k > max_k {
            return None;
        }

        // A gram ending at the last committed token has no continuation.
        self.catch_up(n - 1);
        let mut query = [0; KMAX];
        let split = max_k - mtp.len();
        query[..split].copy_from_slice(&self.toks[n - split..]);
        query[split..max_k].copy_from_slice(mtp);
        for k in (min_k..=max_k).rev() {
            let gram = &query[max_k - k..max_k];
            let Some(&e) = self.maps[k - KMIN].get(&hash(gram)) else {
                continue;
            };
            let after = e as usize + 1;
            // A hash collision cannot authorize copying.
            if &self.toks[after - k..after] != gram {
                return None;
            }
            let mut extra = &self.toks[after..after + (cap - mtp.len()).min(n - after)];
            for start in 0..after - k {
                if self.toks[start] != gram[0] || &self.toks[start..start + k] != gram {
                    continue;
                }
                let previous = &self.toks[start + k..];
                if let Some(i) = extra.iter().zip(previous).position(|(a, b)| a != b) {
                    if i == 0 {
                        // A shorter gram would include this conflict too.
                        return None;
                    }
                    extra = &extra[..i];
                }
            }
            return Some(Proposal {
                k,
                tokens: extra.to_vec(),
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::verdict;

    #[test]
    fn only_a_draft_completes_the_longest_match() {
        let mut idx = SuffixIndex::over(vec![
            1, 2, 3, 4, 5, 6, 7, 8, 90, 91, 92, 3, 4, 5, 6, 7, 8, 99, 1, 2, 3, 4, 5, 6,
        ]);
        assert!(idx.propose(3).unwrap().k < 8);
        let before = idx.tokens().to_vec();
        let p = idx.bridge(&[7, 8], 8, 5).unwrap();
        assert_eq!(
            p,
            Proposal {
                k: 8,
                tokens: vec![90, 91, 92]
            }
        );
        assert_eq!(idx.tokens(), before);
        assert!(idx.bridge(&[7, 9], 8, 5).is_none());
    }

    #[test]
    fn ambiguity_stops_at_the_first_disagreement() {
        for (next, expected) in [(9, None), (4, Some(vec![4]))] {
            let mut idx = SuffixIndex::over(vec![1, 2, 3, 4, 5, 1, 2, 3, next, 6, 1, 2]);
            assert_eq!(idx.bridge(&[3], 3, 5).map(|p| p.tokens), expected);
        }
        let mut idx = SuffixIndex::over(vec![1, 2, 3, 4, 5, 1, 2, 3, 4, 5, 1, 2]);
        assert_eq!(idx.bridge(&[3], 3, 3).unwrap().tokens, [4, 5]);
    }

    #[test]
    fn width_and_remaining_budget_include_mtp() {
        let mut idx = SuffixIndex::over((1..=15).chain([1, 2, 3]).collect());
        for width in 1usize..=12 {
            for left in 1usize..=13 {
                let cap = (width - 1).min(left - 1);
                let extra = idx.bridge(&[4, 5], 5, cap);
                if cap <= 2 {
                    assert!(extra.is_none());
                } else {
                    assert_eq!(
                        extra.unwrap().tokens,
                        (6..6 + (cap - 2) as u32).collect::<Vec<_>>()
                    );
                }
            }
        }
        assert_eq!(idx.bridge(&[4, 5], 5, usize::MAX).unwrap().tokens.len(), 13);
        assert!(idx.bridge(&[], 3, 9).is_none());
        assert!(idx.bridge(&[1, 2, 3], 3, 9).is_none());
        assert!(idx.bridge(&[4, 5], usize::MAX, 9).is_none());
        assert!(SuffixIndex::default().bridge(&[1], 3, 9).is_none());
    }

    #[test]
    fn rejection_and_eos_keep_unconfirmed_tokens_out_of_history() {
        let prompt = vec![1, 2, 3, 4, 5, 6, 7, 1, 2];
        let mut idx = SuffixIndex::over(prompt.clone());
        for (samples, expected) in [
            ([8, 4, 5, 6, 7], vec![8]),
            ([3, 4, 8, 6, 7], vec![3, 4, 8]),
            ([3, 4, 5, 6, 7], vec![3, 4, 5]),
        ] {
            idx.mark();
            let mut drafts = vec![3, 4];
            drafts.extend(idx.bridge(&drafts, 4, 4).unwrap().tokens);
            assert_eq!(drafts, [3, 4, 5, 6]);
            let v = verdict(&drafts, &samples, &[5]);
            assert_eq!(v.taken, expected);
            idx.feed(&v.taken);
            assert_eq!(&idx.tokens()[prompt.len()..], expected);
            idx.bridge(&[4], 3, 3);
            idx.rollback();
            assert_eq!(idx.tokens(), prompt);
            assert_eq!(idx.maps, SuffixIndex::over(prompt.clone()).maps);
        }
    }

    #[test]
    fn collision_and_rewritten_prefix() {
        let mut idx = SuffixIndex::over(vec![1, 2, 3, 4, 5, 1, 2]);
        idx.maps[0].insert(hash(&[1, 2, 3]), 3);
        assert!(idx.bridge(&[3], 3, 3).is_none());
        idx.truncate(2);
        idx.feed(&[3, 6, 7, 1, 2]);
        assert_eq!(idx.bridge(&[3], 3, 3).unwrap().tokens, [6, 7]);
    }
}
