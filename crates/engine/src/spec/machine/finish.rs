//! Close the active sequence and account for partially consumed prompts.
use super::*;

impl Gen<'_> {
    /// Books the sequence into the session (the decoder must be on this generation's sequence) and
    /// gives the result.
    pub fn finish(mut self, sess: &mut Session) -> Generated {
        if self.phase == Phase::Rounds {
            // stopped from outside between two rounds
            self.cancelled = true;
            self.rounds_done();
        }
        if !self.cut && self.phase == Phase::Done {
            sess.fed = self.pos0;
            sess.seq = self.seq.clone();
            self.plan.mark(&mut sess.seq);
            sess.spec = self.spec;
            sess.np = self.np;
            if !self.defer_end {
                sess.pin(self.np - 1);
            }
            if !self.cancelled {
                sess.complete_lease(&mut self.st);
            }
            let index = std::mem::take(&mut self.index);
            sess.keep_index(self.cfg.suffix.map(|_| index));
        }
        // The last prompt token is decoded in the first generation round.
        // On a disconnect, only count prompt work actually submitted.
        if self.produced() == 0 {
            self.st.prompt_unread = self.np - self.pos;
        }
        Generated {
            tokens: self.seq.get(self.np..).unwrap_or(&[]).to_vec(),
            eog: self.eog,
            stats: self.st,
            drafts: self.drafts_log,
            first_logits: self.first_logits,
            cancelled: self.cancelled,
        }
    }
}
