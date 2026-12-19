//! Request-local, opt-in backoff for solo MTP. Only the number of drafts
//! requested changes. Every draft still goes through the usual margin and
//! target checks. No timers, moving averages or state shared between requests.

const REJECTIONS: u8 = 3;
const SHORT_ROUNDS: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Controller {
    Off,
    /// Number of consecutive rounds that failed on the first draft.
    Full(u8),
    /// Remaining one-draft rounds before a mandatory full-depth probe.
    Short(u8),
    Probe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Bypass,
    Full,
    Short,
    Probe,
}

impl Controller {
    pub(super) fn new(enabled: bool, tracks_tools: bool) -> Self {
        // Without region markers we cannot safely distinguish tool calls.
        if enabled && tracks_tools {
            Self::Full(0)
        } else {
            Self::Off
        }
    }

    /// The caller has already selected any suffix and applied the context,
    /// output and scheduler caps. Pairs can ask for at most one draft.
    pub(super) fn choose(self, drafts: usize, tool: bool) -> Choice {
        if drafts < 2 || tool {
            return Choice::Bypass;
        }
        match self {
            Self::Off => Choice::Bypass,
            Self::Full(_) => Choice::Full,
            Self::Short(_) => Choice::Short,
            Self::Probe => Choice::Probe,
        }
    }

    /// Only learn from committed pure MTP rounds. The final target token
    /// does not count as an accepted draft. A successful short round earns
    /// an early probe. Recover only after the second draft pays off.
    pub(super) fn commit(&mut self, choice: Choice, accepted: usize) {
        if choice == Choice::Bypass {
            return;
        }
        *self = match *self {
            Self::Off => Self::Off,
            Self::Full(_) if accepted > 0 => Self::Full(0),
            Self::Full(n) if n + 1 < REJECTIONS => Self::Full(n + 1),
            Self::Full(_) => Self::Short(SHORT_ROUNDS),
            Self::Short(n) if accepted == 0 && n > 1 => Self::Short(n - 1),
            Self::Short(_) => Self::Probe,
            Self::Probe if accepted >= 2 => Self::Full(0),
            Self::Probe => Self::Short(SHORT_ROUNDS),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::{Choice::*, Controller};

    fn replay(c: &mut Controller, accepted: &[usize]) -> Vec<super::Choice> {
        accepted
            .iter()
            .map(|&n| {
                let choice = c.choose(2, false);
                c.commit(choice, n);
                choice
            })
            .collect()
    }

    #[test]
    fn shortens_only_after_consecutive_first_rejections() {
        let mut c = Controller::new(true, true);
        assert_eq!(
            replay(&mut c, &[0, 0, 1, 0, 0, 0, 0]),
            [Full, Full, Full, Full, Full, Full, Short]
        );
    }

    #[test]
    fn mandatory_probe_retries_then_recovers() {
        let mut c = Controller::new(true, true);
        assert_eq!(
            replay(&mut c, &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0]),
            [
                Full, Full, Full, Short, Short, Short, Probe, Short, Short, Short, Probe, Full
            ]
        );
    }

    #[test]
    fn early_probe_requires_two_accepted_drafts_to_recover() {
        let mut c = Controller::new(true, true);
        assert_eq!(
            replay(&mut c, &[0, 0, 0, 1, 1, 1, 2, 0]),
            [Full, Full, Full, Short, Probe, Short, Probe, Full]
        );
    }

    #[test]
    fn excluded_rounds_and_abandoned_plans_do_not_spend_a_probe() {
        let mut c = Controller::new(true, true);
        replay(&mut c, &[0, 0, 0]);
        for expected in [Short, Probe] {
            for (cap, tool) in [(0, false), (1, false), (2, true), (3, true)] {
                let choice = c.choose(cap, tool);
                assert_eq!(choice, Bypass);
                c.commit(choice, 2);
            }
            assert_eq!(c.choose(3, false), expected);
            assert_eq!(c.choose(2, false), expected);
            c.commit(expected, 1);
        }
        assert_eq!(c.choose(3, false), Short);
    }

    #[test]
    fn opt_in_requires_tool_tracking_and_history_is_local() {
        for (on, tracked) in [(false, false), (false, true), (true, false)] {
            let mut c = Controller::new(on, tracked);
            assert_eq!(replay(&mut c, &[0; 8]), [Bypass; 8]);
        }
        let mut first = Controller::new(true, true);
        replay(&mut first, &[0, 0, 0]);
        let second = Controller::new(true, true);
        assert_eq!(first.choose(2, false), Short);
        assert_eq!(second.choose(2, false), Full);
    }
}
