//! One private head evaluation without a sampling round.
use super::*;

impl Gen<'_> {
    /// Consume a private machine before the first sampling round.
    pub fn raw_pair(mut self, d: &mut Decoder, labels: [u32; 2], full: bool) -> Result<[f32; 2]> {
        if !self.private_side
            || self.spec
            || self.phase != Phase::Rounds
            || self.produced() != 0
            || self.gone()
        {
            return Err(gpu::Error::Missing("not a fresh private head".into()));
        }
        let at = self.pos0;
        gather::window(
            self.w,
            &self.seq[..at],
            &self.seq[at..=at],
            &mut self.window_ple,
        );
        d.score_step(self.seq[at], at as u32, &self.window_ple, labels, full)
    }
}
