//! Pin one reachable boundary. Never shorten a chunk to accommodate a hint.
use super::*;

fn boundary(pos: usize, next: usize, at: usize, np: usize) -> bool {
    pos > 0 && pos < np - 1 && pos <= at && at < pos + next
}

impl Gen<'_> {
    /// The final prefill slice can include a short editable tail before
    /// the generation header. Replay it from the real rendered text.
    pub const SIDE_TAIL_MAX: u32 = 64;

    pub fn side_ready(&self) -> bool {
        self.phase == Phase::Prompt
            && self.np - self.pos <= Self::SIDE_TAIL_MAX as usize
            && self.pos > 0
            && self.hdrs.last() == Some(&self.pos)
    }

    pub(super) fn crosses_header(&self, pos: usize) -> bool {
        self.hdrs.iter().any(|&h| h > pos && h < pos + MAX_COLS)
    }
    pub(super) fn prompt_chunk(&self, pos: usize, cap: usize) -> usize {
        self.ch.at(pos, &self.hdrs).min(cap.max(64))
    }

    pub(super) fn fork_checkpoint(
        &mut self,
        dec: &mut Decoder,
        sess: &mut Session,
        cap: usize,
    ) -> Result<()> {
        let Some(at) = self.st.swarm.as_ref().and_then(|d| d.fork_at) else {
            return Ok(());
        };
        let pos = self.pos;
        if pos > at || pos >= self.np - 1 {
            return Ok(());
        }
        let n = self.prompt_chunk(pos, cap);
        let chunk =
            self.cfg.prefill && dec.prefill_fits(pos as u32, n as u32) && n >= self.ch.min(pos, n);
        let next = if chunk && (!self.spec || dec.prefill_ready(pos as u32)) {
            n
        } else if !chunk && self.cfg.prompt_window && self.np - 1 - pos > MAX_COLS {
            MAX_COLS
        } else {
            1
        };
        if !boundary(pos, next, at, self.np) {
            return Ok(());
        }
        let d = self.st.swarm.as_mut().unwrap();
        if d.shadow {
            d.checkpoint = Some(pos);
            return Ok(());
        }
        if dec.checkpoint_at(pos as u32) != Some(pos as u32) {
            let tok = self.spec.then(|| self.prompt[pos]);
            checkpoint(dec, &mut self.st, pos, tok, &self.keep)?;
        }
        if dec.checkpoint_at(pos as u32) == Some(pos as u32) {
            self.keep.push(pos);
            self.st.swarm.as_mut().unwrap().checkpoint = Some(pos);
            sess.marks.lease.as_mut().unwrap().pin = Some(pos);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_boundary_and_partial_groups() {
        for at in [
            1023, 1024, 1025, 4095, 4096, 4097, 4098, 4099, 131071, 131072, 131073,
        ] {
            let chosen = (1024..140000)
                .step_by(1024)
                .filter(|&p| boundary(p, 1024, at, 140000))
                .collect::<Vec<_>>();
            assert_eq!(
                chosen,
                if at < 1024 {
                    vec![]
                } else {
                    vec![at / 1024 * 1024]
                }
            );
        }
        assert!(!boundary(1024, 1024, 1024, 1025));
    }
}
