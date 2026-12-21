//! Optional solo policies. Only confirmed tokens enter the position estimate.
use super::*;
use std::collections::HashMap;

const ANCHOR: usize = 12;
const LOOKBACK: usize = 64;

#[derive(Default)]
pub(in super::super) struct CopyPolicy {
    enabled: bool,
    index: Option<HashMap<[u32; ANCHOR], Option<usize>>>,
}

impl CopyPolicy {
    pub(super) fn new() -> Self {
        Self {
            enabled: std::env::var("CRIMSON_COPY_POLICY").as_deref() == Ok("long"),
            index: None,
        }
    }

    pub(super) fn long() -> Self {
        Self {
            enabled: true,
            index: None,
        }
    }

    fn locate(&mut self, prompt: &[u32], tail: &[u32]) -> Option<usize> {
        let key: &[u32; ANCHOR] = tail.last_chunk()?;
        let map = self.index.get_or_insert_with(|| {
            let mut m = HashMap::new();
            for (i, w) in prompt.windows(ANCHOR).enumerate() {
                let key: [u32; ANCHOR] = w.try_into().unwrap();
                m.entry(key)
                    .and_modify(|v| *v = None)
                    .or_insert(Some(i + ANCHOR));
            }
            m
        });
        *map.get(key)?
    }

    // A later short match may refer to a different function. Require stronger
    // left context than that match AND a unique anchor in the prompt. Any
    // earlier anchor must extend verbatim up to the last committed token.
    fn longer(
        &mut self,
        prompt: &[u32],
        output: &[u32],
        old: usize,
        count: usize,
    ) -> Option<suffix::Proposal> {
        let n = output.len();
        for k in (old + 1).max(ANCHOR)..=n.min(LOOKBACK) {
            let tail = &output[n - k..];
            let Some(after) = self.locate(prompt, &tail[..ANCHOR]) else {
                continue;
            };
            let start = after - ANCHOR;
            let end = start + k;
            // A unique anchor that disagrees further right also rules out all
            // longer matches that would contain that same anchor.
            if prompt.get(start..end)? != tail {
                return None;
            }
            return Some(suffix::Proposal {
                k,
                tokens: prompt.get(end..end + count)?.to_vec(),
            });
        }
        None
    }
}
impl Gen<'_> {
    pub(in super::super) fn prepare_copy(&mut self, r: &mut Round, tamper: bool, width: usize) {
        let policy = &mut self.full_two.copy;
        if !policy.enabled
            || width != 12
            || self.private_side
            || tamper
            || self.region != suffix::Region::Answer
            || r.cap == 0
            || self.adaptive != adaptive::Controller::Off
            || self.np > 32768
        {
            return;
        }
        let Some(p) = &mut r.proposal else {
            return;
        };
        if p.tokens.len() < 3 {
            return;
        }
        let Some(pol) = self.cfg.suffix else {
            return;
        };
        let Some(marks) = pol.marks else {
            return;
        };
        if pol.min_k[self.region as usize] != Some(8) {
            return;
        }
        let special = |id: &u32| marks.contains(id) || self.cfg.eog.contains(id);
        let output = &self.seq[self.np..];
        if output.iter().rev().take(ANCHOR).any(special) {
            return;
        }
        let Some(shared) = self.index.matched_left(p.k, LOOKBACK) else {
            return;
        };
        if output.len() >= ANCHOR
            && shared < LOOKBACK
            && let Some(long) = policy.longer(self.prompt, output, shared, p.tokens.len())
            && long.tokens != p.tokens
            && !output[output.len() - long.k..].iter().any(special)
            && !long.tokens.iter().any(special)
        {
            *p = long;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn longer_requires_unique_context() {
        let seq: Vec<u32> = (0..92).collect();
        let mut c = CopyPolicy::default();
        for k in 8..64 {
            let hit = c.longer(&seq, &seq[..70], k, 11).unwrap();
            assert!(hit.k > k);
            assert_eq!(hit.tokens, seq[70..81]);
        }
        assert!(c.longer(&seq, &seq[..70], 64, 11).is_none());
        assert!(c.longer(&seq, &seq[..11], 8, 11).is_none());
        assert!(c.longer(&seq, &seq[..90], 8, 11).is_none());
        let twice = [seq.clone(), seq.clone()].concat();
        assert!(
            CopyPolicy::default()
                .longer(&twice, &seq[..50], 8, 11)
                .is_none()
        );
        let mut changed = seq.clone();
        changed[68] = 888;
        assert!(c.longer(&seq, &changed[..70], 18, 11).is_none());
    }
    #[test]
    fn shared_left_context_is_bounded() {
        let mut idx = suffix::SuffixIndex::default();
        let mut seq: Vec<u32> = (0..70).collect();
        seq.push(99);
        seq.extend(0..70);
        idx.feed(&seq);
        let hit = idx.propose(11).unwrap();
        assert_eq!(idx.matched_left(hit.k, LOOKBACK), Some(64));
        assert_eq!(idx.matched_left(hit.k, 100), Some(70));
        assert_eq!(idx.matched_left(0, 100), None);
    }
    #[test]
    fn anchor_must_be_unique() {
        let p: Vec<u32> = (0..35).collect();
        let twice = [p.clone(), p.clone()].concat();
        assert_eq!(CopyPolicy::default().locate(&p, &p[..17]), Some(17));
        assert_eq!(CopyPolicy::default().locate(&twice, &p[..17]), None);
        assert_eq!(CopyPolicy::default().locate(&p, &p[..11]), None);
    }
    #[test]
    fn prefer_prompt_only_for_a_strictly_longer_context() {
        let prompt: Vec<u32> = (0..100).collect();
        let mut output: Vec<u32> = (20..40).collect();
        output.push(999);
        output.extend(0..40);
        let mut idx = suffix::SuffixIndex::default();
        idx.feed(&prompt);
        idx.feed(&output);
        let recent = idx.propose(11).unwrap();
        assert_eq!(recent.tokens[0], 999);
        let shared = idx.matched_left(recent.k, LOOKBACK).unwrap();
        assert_eq!(shared, 20);
        let mut policy = CopyPolicy::default();
        let better = policy.longer(&prompt, &output, shared, 11).unwrap();
        assert!(better.k > shared);
        assert_eq!(better.tokens, prompt[40..51]);
        assert!(policy.longer(&prompt, &output, 40, 11).is_none());
        assert_eq!(idx.propose(11).unwrap(), recent);
    }

    #[test]
    fn a_repeated_anchor_can_use_unique_left_context() {
        let mut prompt: Vec<u32> = (0..60).collect();
        prompt.extend(10..22);
        let mut policy = CopyPolicy::default();
        assert!(policy.locate(&prompt, &prompt[..22]).is_none());
        let p = policy.longer(&prompt, &prompt[..22], 8, 3).unwrap();
        assert_eq!(p.k, 13);
        assert_eq!(p.tokens, vec![22, 23, 24]);
        assert!(CopyPolicy::default().index.is_none());
    }
}
