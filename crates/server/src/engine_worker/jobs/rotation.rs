//! One scheduled unit is one verify window or one bounded prompt step.
//! Seat numbers are transferred from the queues to the worker and back.
//! A finished request leaves no stale entry when its seat is reused.
use engine::spec::Phase;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Rotation {
    ready: VecDeque<usize>,
    prompts: VecDeque<usize>,
    since: u8,
}

#[derive(Debug, PartialEq)]
pub(super) struct Turn {
    seats: [usize; 2],
    len: usize,
    pub prefill: bool,
}

impl Turn {
    pub fn seats(&self) -> &[usize] {
        &self.seats[..self.len]
    }
}

impl Rotation {
    const WINDOWS: u8 = 4;

    pub fn push(&mut self, i: usize, phase: Phase) {
        debug_assert!(!self.ready.contains(&i) && !self.prompts.contains(&i));
        match phase {
            Phase::Prompt => self.prompts.push_back(i),
            Phase::Rounds => self.ready.push_back(i),
            Phase::Done => {}
        }
    }

    pub fn next(&mut self) -> Option<Turn> {
        if (self.ready.is_empty() || self.since >= Self::WINDOWS)
            && let Some(i) = self.prompts.pop_front()
        {
            self.since = 0;
            return Some(Turn {
                seats: [i, 0],
                len: 1,
                prefill: true,
            });
        }
        let i = self.ready.pop_front()?;
        let j = self.ready.pop_front();
        self.since = self.since.saturating_add(1);
        Some(Turn {
            seats: [i, j.unwrap_or_default()],
            len: 1 + usize::from(j.is_some()),
            prefill: false,
        })
    }
}

#[cfg(test)]
mod tests;
