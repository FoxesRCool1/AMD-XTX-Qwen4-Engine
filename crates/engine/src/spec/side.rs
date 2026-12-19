//! Text-only branches. Session identity is checked by the worker, the
//! checkpoint and exact rendered token prefix by the engine.
use super::*;

/// Only a missing or out-of-range checkpoint permits a cold serial retry.
#[derive(Debug)]
pub enum SideError {
    NoCheckpoint(String),
    Refused(String),
}

pub struct SideStart<'g> {
    pub lease: crate::decode::SideLease<'g>,
    pub private: Session,
    pub end: (u32, Option<u32>),
    pub fork: u32,
}

impl Session {
    pub fn side_start<'g>(
        &self,
        d: &Decoder<'g>,
        prompt: &[u32],
        output: usize,
        limit: usize,
    ) -> std::result::Result<SideStart<'g>, SideError> {
        if prompt.is_empty() || d.seq_count() != 1 || !d.kv_q8 {
            return Err(SideError::Refused(
                "side requires a single Q8 sequence".into(),
            ));
        }
        let fork = self.side_fork(prompt, output, limit, |at| d.checkpoint_at(at))?;
        let n = fork as usize;
        if d.kv_hot()
            .is_some_and(|hot| hot < 4096 + 256 + crate::attn::HOT_AHEAD)
        {
            return Err(SideError::Refused(
                "hot ring too small for side guard".into(),
            ));
        }
        let token = if self.spec {
            Some(
                *self
                    .seq
                    .get(self.fed)
                    .ok_or_else(|| SideError::Refused("missing MTP token".into()))?,
            )
        } else {
            None
        };
        let end = (self.fed as u32, token);
        let private = Session {
            private_side: true,
            fed: n,
            seq: prompt[..=n].to_vec(),
            np: n,
            ..Default::default()
        };
        let lease = d
            .side_lease(fork)
            .map_err(|e| SideError::Refused(e.to_string()))?;
        Ok(SideStart {
            lease,
            private,
            end,
            fork,
        })
    }
}

impl Session {
    fn side_fork(
        &self,
        prompt: &[u32],
        output: usize,
        limit: usize,
        checkpoint_at: impl FnOnce(u32) -> Option<u32>,
    ) -> std::result::Result<u32, SideError> {
        // Leave the final prompt token for decode. An earlier slot only
        // increases the age and replay length if the latest one won't fit.
        let same = common(&self.seq[..self.fed], prompt).min(prompt.len() - 1);
        let fork = checkpoint_at(same as u32)
            .ok_or_else(|| SideError::NoCheckpoint("no common recurrent checkpoint".into()))?;
        self.side_bounds(fork as usize, same, prompt.len(), output, limit)?;
        Ok(fork)
    }

    fn side_bounds(
        &self,
        n: usize,
        same: usize,
        length: usize,
        output: usize,
        limit: usize,
    ) -> std::result::Result<(), SideError> {
        if same > self.fed
            || same >= length
            || n > same
            || output == 0
            || !matches!(limit, 2048 | 4096)
        {
            return Err(SideError::Refused("invalid snapshot boundary".into()));
        }
        if n == 0 || self.np.saturating_sub(n) > 2048 || same - n > 2048 || self.fed - n > 4080 {
            return Err(SideError::NoCheckpoint(
                "snapshot too old for bounded side inference".into(),
            ));
        }
        if length.saturating_sub(n).saturating_add(output) > limit {
            return Err(SideError::NoCheckpoint(format!(
                "side suffix exceeds {limit} positions including output reserve"
            )));
        }
        Ok(())
    }

    /// Keep a checkpoint just before the generation header. Appending a
    /// question instead of the assistant answer can change that header.
    pub fn side_boundary(&mut self, at: usize) {
        let headers = self.next.headers.get_or_insert_default();
        if at > headers.last().copied().unwrap_or_default() {
            headers.push(at);
            self.next.side = Some(at);
        }
    }

    /// Keep a retry's fork checkpoint with its prompt end. A follow-up
    /// replaces the header list but must not evict this tiny interval when
    /// the checkpoint table is full. Never reinsert a lost checkpoint.
    pub(super) fn keep_side(&mut self, start: usize, next: Option<usize>) {
        let kept = &mut self.marks.side;
        kept.retain(|&pos| pos <= start && Some(pos) != next);
        if let Some(pos) = next {
            kept.push(pos);
            if kept.len() > 2 {
                kept.remove(0);
            }
        }
    }
}

#[test]
fn fork_uses_only_fed_common_tokens_and_leaves_one_for_decode() {
    let s = Session {
        seq: vec![1; 5001],
        np: 5000,
        fed: 5000,
        ..Default::default()
    };
    let slots = [512, 4608, 4999, 5000, 5001];
    let at = |max| slots.iter().rev().copied().find(|&n| n <= max);
    let mut prompt = s.seq.clone();
    assert_eq!(s.side_fork(&prompt, 512, 2048, at).unwrap(), 5000);
    assert_eq!(s.side_fork(&prompt[..5000], 512, 2048, at).unwrap(), 4999);
    prompt[4900] = 2;
    assert_eq!(s.side_fork(&prompt, 512, 2048, at).unwrap(), 4608);
    for changed in [1000, 9] {
        prompt[changed] = 2;
        assert!(matches!(
            s.side_fork(&prompt, 512, 2048, at),
            Err(SideError::NoCheckpoint(_))
        ));
    }
}

#[test]
fn old_prefill_and_new_suffix_have_independent_limits() {
    let n = 131072;
    let s = Session {
        np: n,
        fed: n + 512,
        ..Default::default()
    };
    assert!(s.side_bounds(n - 2048, n, n + 10, 100, 4096).is_ok());
    assert!(s.side_bounds(n - 2049, n, n + 10, 100, 4096).is_err());
    assert!(
        s.side_bounds(n - 2049, n - 2048, n + 10, 100, 4096)
            .is_err()
    );
    for limit in [2048, 4096] {
        assert!(s.side_bounds(n, n, n + limit - 512, 512, limit).is_ok());
        assert!(matches!(
            s.side_bounds(n, n, n + limit - 511, 512, limit),
            Err(SideError::NoCheckpoint(_))
        ));
    }
    assert!(matches!(
        s.side_bounds(n + 1, n, n + 50, 1, 2048),
        Err(SideError::Refused(_))
    ));
    assert!(matches!(
        s.side_bounds(n, n, n + 50, 1, 8192),
        Err(SideError::Refused(_))
    ));
    assert!(s.side_bounds(n, n, n + 50, usize::MAX, 2048).is_err());
}

#[cfg(feature = "probe4")]
#[derive(Debug, Default)]
pub struct GroupTrace {
    pub main: usize,
    pub fork: u32,
    pub prefix: usize,
    pub split: usize,
    pub pages: usize,
    pub bytes: u64,
    pub copied: u64,
    pub reserve_ns: u128,
    pub enter_ns: u128,
    pub common_ns: u128,
    pub freeze_ns: u128,
    pub rewind_ns: u128,
    pub release_ns: u128,
    pub rewinds: usize,
}

#[cfg(feature = "probe4")]
impl Session {
    /// Exclusive benchmark path. The caller must discard the worker on GPU
    /// failure. All returns after reservation go through synchronous release.
    pub fn private_group<T>(
        &self,
        d: &mut Decoder,
        prompts: &[&[u32]],
        split: usize,
        output: usize,
        mut prepare: impl FnMut(&mut Decoder, &mut Session, &[u32]) -> Result<()>,
        mut evaluate: impl FnMut(&mut Decoder, &mut Session, &[u32], usize) -> Result<T>,
    ) -> Result<(Vec<T>, GroupTrace)> {
        let start = Instant::now();
        let bad = || gpu::Error::Missing("invalid private group".into());
        let Some(&first) = prompts.first() else {
            return Err(bad());
        };
        if !matches!(prompts.len(), 1 | 2 | 4 | 6)
            || self.fed == 0
            || split >= first.len()
            || output > 8
            || prompts.iter().enumerate().any(|(i, p)| {
                p.len() <= split
                    || p[..split] != first[..split]
                    || p.iter().any(|&v| v >= N_VOCAB)
                    || prompts[..i].contains(p)
            })
        {
            return Err(bad());
        }
        // The generation header and tool call are private to the main turn.
        // Never pick a checkpoint past the earliest branch divergence.
        let prefix = common(&self.seq[..self.fed], &first[..split]);
        let fork = d.checkpoint_at(prefix as u32).ok_or_else(bad)?;
        if prefix - fork as usize > 64 {
            return Err(bad());
        }
        let mut through = self.fed + Gen::SIDE_TAIL_MAX as usize;
        for prompt in prompts {
            self.side_bounds(fork as usize, prefix, prompt.len(), output.max(1), 2048)
                .map_err(|_| bad())?;
            through = through.max(prompt.len() + output);
        }
        let through = u32::try_from(through).map_err(|_| bad())?;
        d.group_budget(fork, through)?;
        let SideStart {
            mut lease,
            mut private,
            end,
            ..
        } = self
            .side_start(d, &first[..=prefix], output.max(1), 2048)
            .map_err(|_| bad())?;
        let mut trace = GroupTrace {
            main: self.fed,
            prefix,
            fork,
            split,
            ..Default::default()
        };
        let result = (|| {
            if !lease.reserve(d, through)? {
                return Err(bad());
            }
            trace.pages = lease.pages();
            trace.bytes = lease.bytes();
            trace.reserve_ns = start.elapsed().as_nanos();
            let t = Instant::now();
            lease.enter(d, end, 0)?;
            trace.enter_ns = t.elapsed().as_nanos();
            let t = Instant::now();
            if split > fork as usize {
                prepare(d, &mut private, &first[..=split])?;
            }
            trace.common_ns = t.elapsed().as_nanos();
            if prompts.len() > 1 {
                let t = Instant::now();
                lease.freeze(d, split as u32)?;
                trace.freeze_ns = t.elapsed().as_nanos();
            }
            let mut rows = Vec::new();
            for (i, p) in prompts.iter().enumerate() {
                if i > 0 {
                    let t = Instant::now();
                    lease.rewind(d, split as u32)?;
                    trace.rewind_ns += t.elapsed().as_nanos();
                    trace.rewinds += 1;
                }
                let mut child = Session {
                    private_side: true,
                    seq: p[..=split].to_vec(),
                    fed: split,
                    np: split,
                    ..Default::default()
                };
                rows.push(evaluate(d, &mut child, p, i)?);
            }
            Ok(rows)
        })();
        let t = Instant::now();
        trace.copied = lease.release(d)?;
        trace.release_ns = t.elapsed().as_nanos();
        Ok((result?, trace))
    }
}
