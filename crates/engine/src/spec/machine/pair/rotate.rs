//! Boundaries between independently scheduled windows.
use super::*;

const _: () = assert!(crate::attn::MAX_RESIDENT_SEQS <= u8::BITS as usize);

fn invalid() -> gpu::Error {
    gpu::Error::Missing("inconsistent resident generation or pair owner".into())
}

impl<'a> Gen<'a> {
    /// Start a text job without displacing any running generation. A forced
    /// close continues on the same seat even if another prefix ranks higher.
    #[allow(clippy::too_many_arguments)]
    pub fn start_resident(
        w: &'a model::Weights,
        dec: &mut Decoder,
        sess: &mut Session,
        running: &[&Gen<'_>],
        keep_live: bool,
        prompt: &'a [u32],
        cfg: Settings<'a>,
    ) -> Result<Gen<'a>> {
        let n = dec.seq_count();
        if n <= 2 || running.len() >= n || sess.away.len() != n || dec.pair_other().is_some() {
            return Err(invalid());
        }
        let live = dec.seq_active();
        let mut pinned = 0u8;
        for g in running {
            let i = g.seq();
            if i >= n || pinned & (1 << i) != 0 || (i == live && keep_live) {
                return Err(invalid());
            }
            if i == live {
                // route() will settle this seat using the session's current end.
                if g.phase() == Phase::Done {
                    return Err(invalid());
                }
                g.book(sess);
            }
            pinned |= 1 << i;
        }
        sess.pinned = if keep_live { !(1 << live) } else { pinned };
        let result = Self::start(w, dec, sess, prompt, cfg);
        sess.pinned = 0;
        result
    }

    /// Time spent waiting behind another job's prefill chunk.
    pub fn wait_for_prefill(&mut self, elapsed: std::time::Duration) {
        if self.phase() == Phase::Rounds {
            self.st.prefill_wait_s += elapsed.as_secs_f64();
        }
    }
}

impl Duo {
    /// Select a solo step or a pair. An empty selection closes a window
    /// before routing a newcomer. The owner of a pending second column must
    /// still be present, including on cancellation and at end of generation.
    pub fn prepare(
        dec: &mut Decoder,
        sess: &mut Session,
        running: &[&Gen<'_>],
        next: &[usize],
    ) -> Result<()> {
        let live = dec.seq_active();
        let owner = |i| running.iter().copied().find(|g| g.seq() == i);
        if next.len() > 2
            || (next.len() == 2 && next[0] == next[1])
            || next.iter().any(|&i| owner(i).is_none())
        {
            return Err(invalid());
        }
        if let Some(other) = dec.pair_other() {
            if owner(live).is_none() {
                return Err(invalid());
            }
            let partner = owner(other).ok_or_else(invalid)?;
            if next.contains(&live) && next.contains(&other) {
                return Ok(());
            }
            // pair_off waits for commit, MTP catch-up and hidden-row copy.
            // Never use the discard variant for a rotating sequence.
            let end = partner.end().ok_or_else(invalid)?;
            dec.pair_off(Some(end))?;
        }
        if let Some(&to) = next.first()
            && !next.contains(&live)
        {
            // seq_switch settles the primary's pending stores and transfers
            // only the two small scratch rows. A finished seat is booked.
            Self::turn(dec, sess, owner(to).ok_or_else(invalid)?, owner(live))?;
        }
        Ok(())
    }
}
