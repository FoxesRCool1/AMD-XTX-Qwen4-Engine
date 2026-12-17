//! Scheduling advice for the opt-in local replay. No buffer handles or token data.
//! The caller resolves the references against the current session on the worker.
use super::{Decoder, Session, Stats, session::Marks};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Reference {
    pub branch: u8,
    pub generation: u64,
}

#[derive(Clone, Debug)]
pub struct Hint {
    pub shadow: bool,
    pub workflow: u64,
    pub branch: u8,
    pub soon: bool,
    pub parent: Option<Reference>,
    pub previous: Option<u64>,
    pub finished: Vec<Reference>,
    pub fork_at: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Lease {
    workflow: u64,
    key: Reference,
    until: Instant,
    soon: bool,
    complete: bool,
    replay_us: u64,
    pub(super) pin: Option<usize>,
}

#[derive(Default, Debug, Clone)]
pub struct Decision {
    pub generation: u64,
    pub shadow: bool,
    pub original: usize,
    pub proposed: usize,
    pub skip: Option<&'static str>,
    pub retain: bool,
    pub fork_at: Option<usize>,
    pub checkpoint: Option<usize>,
    pub replay_us: u64,
    pub victim_us: u64,
    pub fallback: Option<&'static str>,
    pub checkpoint_bytes: u64,
    pub copy_bytes: u64,
    pub copy_s: f64,
    pub copy_gpu_us: f64,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Value {
    #[default]
    Unknown,
    Finished,
    Returning,
    Soon(u64),
    Parent(u64),
}

impl Value {
    pub(super) fn loss(self) -> u64 {
        match self {
            Self::Soon(t) | Self::Parent(t) => t,
            _ => 0,
        }
    }
}

impl Lease {
    pub(super) fn new(h: &Hint, generation: u64, now: Instant) -> Self {
        Self {
            workflow: h.workflow,
            key: Reference {
                branch: h.branch,
                generation,
            },
            until: now + Duration::from_secs(300),
            soon: h.soon,
            complete: false,
            replay_us: 0,
            pin: None,
        }
    }

    pub(super) fn finish(&mut self, us: u64) {
        self.complete = true;
        self.replay_us = self.replay_us.max(us);
    }

    pub(super) fn value(self, h: &Hint, now: Instant) -> Value {
        if self.workflow != h.workflow || !self.complete || now >= self.until {
            Value::Unknown
        } else if h.branch == self.key.branch && h.previous == Some(self.key.generation) {
            Value::Returning
        } else if h.parent == Some(self.key) {
            Value::Parent(self.replay_us)
        } else if h.finished.contains(&self.key) {
            Value::Finished
        } else if self.soon && self.key.branch != h.branch {
            Value::Soon(self.replay_us)
        } else {
            Value::Unknown
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Seat {
    pub index: usize,
    pub value: Value,
    pub empty: bool,
    pub continuation: bool,
    pub reuse: usize,
}

/// Only idle seats are candidates. A finished branch and an empty seat cost
/// nothing to replace. Preserve a matching continuation. Price the suffix
/// still needed on this seat using the measured cold time of the source.
pub(super) fn choose(seats: &[Seat], original: usize) -> usize {
    if seats.iter().all(|s| s.value == Value::Unknown) {
        return original;
    }
    let source = seats.iter().filter(|s| s.reuse > 0).max_by_key(|s| s.reuse);
    let cost = |s: &Seat| {
        let missing = source.map_or(0, |p| {
            p.value.loss().saturating_mul((p.reuse - s.reuse) as u64) / p.reuse as u64
        });
        let explicit = matches!(s.value, Value::Parent(_));
        let own = s.continuation
            && matches!(s.value, Value::Returning | Value::Unknown)
            && s.index == original;
        let loss = if own { 0 } else { s.value.loss() };
        (
            !own,
            explicit,
            !s.empty && s.value != Value::Finished,
            loss.saturating_add(missing),
            s.index != original,
        )
    };
    seats
        .iter()
        .min_by_key(|s| cost(s))
        .map_or(original, |s| s.index)
}

/// Compare parking against the cost of replaying the outgoing state.
/// Only the worker holding a completed, acknowledged generation can be
/// treated as disposable. Unknown return probabilities keep the control.
pub(super) fn skip(live: Value, victim_us: u64) -> Option<&'static str> {
    match live {
        Value::Finished => Some("finished"),
        Value::Soon(t) if victim_us > t => Some("cheaper_replay"),
        _ => None,
    }
}

impl Decision {
    pub(super) fn copied(&mut self, dec: &Decoder, n: usize, start: Instant) {
        self.copy_s += start.elapsed().as_secs_f64();
        self.copy_bytes += dec.fork_bytes(n as u32);
    }
}

impl Marks {
    pub(super) fn value(&self, h: &Hint, now: Instant) -> Value {
        self.lease.map_or(Value::Unknown, |l| l.value(h, now))
    }

    pub(super) fn preferred(&self, h: Option<&Hint>, now: Instant) -> bool {
        h.is_some_and(|h| {
            !h.shadow && matches!(self.value(h, now), Value::Parent(_) | Value::Returning)
        })
    }

    pub(super) fn fork_pin(&self) -> Option<usize> {
        self.lease.filter(|l| Instant::now() < l.until)?.pin
    }
}

impl Session {
    /// Stage advice for one generation. IDs convey no rights to a prefix.
    pub fn set_swarm(&mut self, hint: Option<Hint>) {
        self.hint = hint;
        self.continued = false;
    }

    /// The next generation goes on from the last one's own tokens (the forced close of a
    /// spent thinking budget). It is the same request: the lease keeps the generation the
    /// client is told and the replay time of the whole prompt, and no advice is read twice.
    pub fn continue_swarm(&mut self) {
        self.hint = None;
        self.continued = true;
    }

    /// The lease a new generation replaces. `None`: a continuation, which keeps it.
    fn retire_lease(&mut self) -> Option<Option<Lease>> {
        (!std::mem::take(&mut self.continued)).then(|| self.marks.lease.take())
    }

    pub(super) fn advise(&self, st: &mut Stats, dec: &Decoder) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        if let Some(h) = &self.hint {
            st.swarm = Some(Decision {
                generation: NEXT.fetch_add(1, Ordering::Relaxed),
                shadow: h.shadow,
                fork_at: h.fork_at.filter(|_| h.soon),
                checkpoint_bytes: dec.checkpoint_bytes(),
                ..Decision::default()
            });
        }
    }

    pub(super) fn start_lease(&mut self, st: &mut Stats, dec: &Decoder, start: usize) {
        let Some(old) = self.retire_lease() else {
            return;
        };
        let (Some(h), Some(d)) = (self.hint.take(), &mut st.swarm) else {
            return;
        };
        let mut lease = Lease::new(&h, d.generation, Instant::now());
        if let Some(last) =
            old.filter(|l| l.value(&h, Instant::now()) == Value::Returning && start > 0)
        {
            lease.replay_us = last.replay_us;
        }
        if !h.shadow
            && let Some(at) = d.fork_at
        {
            lease.pin = dec
                .checkpoint_at(at.min(start) as u32)
                .filter(|&p| p > 0)
                .map(|p| p as usize);
            d.checkpoint = lease.pin;
        }
        self.marks.lease = Some(lease);
    }

    pub(super) fn complete_lease(&mut self, st: &mut Stats) {
        if let (Some(l), Some(d)) = (&mut self.marks.lease, &mut st.swarm)
            && l.key.generation == d.generation
        {
            l.finish(((st.prompt_s - st.pre_resume_s).max(0.0) * 1e6) as u64);
            d.replay_us = l.replay_us;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_requires_exact_completed_generation() {
        let now = Instant::now();
        let mut h = Hint {
            shadow: false,
            workflow: 3,
            branch: b'B',
            soon: true,
            parent: None,
            previous: None,
            finished: vec![],
            fork_at: None,
        };
        let mut l = Lease::new(&h, 4, now);
        h.branch = b'C';
        h.finished.push(l.key);
        assert_eq!(l.value(&h, now), Value::Unknown);
        l.finish(1100);
        assert_eq!(l.value(&h, now), Value::Finished);
        h.finished[0].generation = 5;
        assert_eq!(l.value(&h, now), Value::Soon(1100));
        h.parent = Some(l.key);
        assert_eq!(l.value(&h, now), Value::Parent(1100));
        assert_eq!(l.value(&h, now + Duration::from_secs(300)), Value::Unknown);
        h.workflow = 4;
        assert_eq!(l.value(&h, now), Value::Unknown);
    }

    #[test]
    fn continuation_keeps_the_lease_of_its_request() {
        let h = Hint {
            shadow: false,
            workflow: 1,
            branch: b'P',
            soon: true,
            parent: None,
            previous: None,
            finished: vec![],
            fork_at: None,
        };
        let lease = Lease::new(&h, 7, Instant::now());
        let mut sess = Session::default();
        sess.marks.lease = Some(lease);
        sess.set_swarm(Some(h));
        sess.continue_swarm();
        assert!(sess.hint.is_none());
        assert_eq!(sess.retire_lease(), None);
        assert_eq!(sess.marks.lease, Some(lease));
        // the next request replaces it as before
        assert_eq!(sess.retire_lease(), Some(Some(lease)));
        assert_eq!(sess.marks.lease, None);
        sess.marks.lease = Some(lease);
        sess.continue_swarm();
        sess.set_swarm(None);
        assert_eq!(sess.retire_lease(), Some(Some(lease)));
    }

    #[test]
    fn parent_or_live() {
        let parent = Seat {
            index: 0,
            value: Value::Parent(60000),
            empty: false,
            continuation: true,
            reuse: 600,
        };
        let child = Seat {
            index: 1,
            value: Value::Finished,
            empty: false,
            continuation: false,
            reuse: 0,
        };
        assert_eq!(choose(&[parent, child], 0), 1);
        assert_eq!(choose(&[parent], 0), 0);
        assert_eq!(skip(child.value, 0), Some("finished"));
        assert_eq!(skip(Value::Unknown, 60000), None);
        assert_eq!(skip(Value::Soon(60000), 60000), None);
        assert_eq!(skip(Value::Soon(50000), 60000), Some("cheaper_replay"));
    }
}
