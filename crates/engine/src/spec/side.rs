//! Text-only branches. Session identity is checked by the worker, the
//! checkpoint and exact rendered token prefix by the engine.
use super::*;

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
    ) -> std::result::Result<SideStart<'g>, String> {
        if self.fed == 0 || prompt.is_empty() || d.seq_count() != 1 || !d.kv_q8 {
            return Err("side requires a warm single Q8 sequence".into());
        }
        let same = common(&self.seq[..self.fed], prompt).min(prompt.len() - 1);
        let fork = d
            .checkpoint_at(same as u32)
            .ok_or("no common recurrent checkpoint")?;
        let n = fork as usize;
        self.side_bounds(n, same, prompt.len(), output, limit)?;
        if d.kv_hot()
            .is_some_and(|hot| hot < 4096 + 256 + crate::attn::HOT_AHEAD)
        {
            return Err("hot ring too small for side guard".into());
        }
        let token = if self.spec {
            Some(*self.seq.get(self.fed).ok_or("missing MTP token")?)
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
        let lease = d.side_lease(fork).map_err(|e| e.to_string())?;
        Ok(SideStart {
            lease,
            private,
            end,
            fork,
        })
    }
}

impl Session {
    fn side_bounds(
        &self,
        n: usize,
        same: usize,
        length: usize,
        output: usize,
        limit: usize,
    ) -> std::result::Result<(), String> {
        if same > self.fed || same >= length || n > same || output == 0 {
            return Err("invalid snapshot boundary".into());
        }
        if n == 0 || self.np.saturating_sub(n) > 2048 || same - n > 2048 || self.fed - n > 4080 {
            return Err("snapshot too old for bounded side inference".into());
        }
        if !matches!(limit, 2048 | 4096) || length.saturating_sub(n).saturating_add(output) > limit
        {
            return Err(format!(
                "side suffix exceeds {limit} positions including output reserve"
            ));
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
        assert!(s.side_bounds(n, n, n + limit - 511, 512, limit).is_err());
    }
    assert!(s.side_bounds(n + 1, n, n + 50, 1, 2048).is_err());
    assert!(s.side_bounds(n, n, n + 50, usize::MAX, 2048).is_err());
}
