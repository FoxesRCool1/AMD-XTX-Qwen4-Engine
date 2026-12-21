//! Request-local depth selection for regular solo rounds.
//! This only shortens a depth-three draft, whether selected automatically or explicitly.
//! Neither proposals nor speculative state can bypass target verification.
use super::*;
mod copy;
mod recent;
use copy::CopyPolicy;

pub(super) struct Gate {
    pub(super) enabled: bool,
    wide: bool,
    pub(super) limit_to_four: bool,
    pub(super) copy: CopyPolicy,
    recent: recent::Recent,
}

impl Gate {
    pub(super) fn new() -> Self {
        let mode = std::env::var("CRIMSON_FULL_TWO").unwrap_or_default();
        let wide = mode == "wide";
        Self {
            wide,
            limit_to_four: false,
            copy: CopyPolicy::new(),
            recent: recent::Recent::default(),
            enabled: (wide || mode == "balanced")
                && std::env::var_os("CRIMSON_ADAPTIVE_MTP").is_none()
                && (wide || std::env::var_os("CRIMSON_DRAFT_BRIDGE").is_none()),
        }
    }
}

impl Gen<'_> {
    /// Call before the first round. A stop string can end inside a committed
    /// window. Keep the configured baseline profile in that case, including
    /// its existing token accounting and sampler advancement.
    pub fn configure_solo(&mut self, auto_wide: bool, has_stop_strings: bool) {
        if has_stop_strings {
            self.full_two.enabled = false;
            self.full_two.copy = CopyPolicy::default();
            // The unpinned server historically committed at most four tokens.
            // Retain the selected width for manually configured W12 profiles.
            self.full_two.limit_to_four = auto_wide;
        } else if auto_wide && self.cfg.depth == Depth::XTX_SOLO && !self.private_side {
            self.full_two.enabled = true;
            self.full_two.wide = true;
            self.full_two.copy = CopyPolicy::long();
            self.bridge = true;
        }
    }

    pub(super) fn select_full_two(&mut self, r: &mut Round, tamper: bool, width: usize) {
        let gate = &mut self.full_two;
        if !gate.enabled {
            return;
        }
        let required = if gate.wide { 12 } else { 4 };
        if width != required
            || self.private_side
            || tamper
            || (self.bridge && !gate.wide)
            || self.adaptive != adaptive::Controller::Off
            || !matches!(self.region, suffix::Region::Answer | suffix::Region::Think)
            || self.cfg.suffix.is_none_or(|p| p.marks.is_none())
            || r.n_mtp != 3
            || r.cap != 3
            || self.cfg.depth.drafts() != 3
        {
            gate.recent = recent::Recent::default();
            return;
        }
        let k = gate.recent.choose();
        r.n_mtp = k;
        r.cap = k;
        r.full_two = true;
    }

    pub(super) fn finish_full_two(
        &mut self,
        r: &Round,
        source: DraftSource,
        taken: &[u32],
        eog: bool,
    ) {
        // The bridge decision is made after depth selection. Never learn from a
        // mixed round, a tool transition, or tokens after the first rejection.
        if r.full_two
            && source == DraftSource::Mtp
            && !eog
            && self
                .cfg
                .suffix
                .and_then(|p| p.marks)
                .is_some_and(|ids| !taken.iter().any(|id| ids.contains(id)))
        {
            self.full_two.recent.commit(r.n_mtp, taken.len() - 1);
        } else {
            self.full_two.recent = recent::Recent::default();
        }
    }
}
