//! Small, bounded draft policy for automatic and explicit three-draft profiles.
//! Only the accepted prefix counts. An unavailable second draft is unobserved.

#[derive(Debug, Default)]
pub(super) struct Recent {
    first: u8,
    first_seen: u8,
    both: u8,
    both_seen: u8,
    low: u8,
    last: u8,
}

impl Recent {
    pub(super) fn choose(&self) -> usize {
        if self.last == 1 && self.low >= 8 {
            return 2;
        }
        let wish = if self.first_seen == 8 && self.first.count_ones() <= 3 {
            1
        } else if self.both_seen == 6 && self.both.count_ones() >= 4 {
            3
        } else {
            2
        };
        match (self.last, wish) {
            (1, 3) | (3, 1) => 2,
            _ => wish,
        }
    }

    pub(super) fn commit(&mut self, paid: usize, accepted: usize) {
        debug_assert!((1..=3).contains(&paid) && accepted <= paid);
        self.first = (self.first << 1) | u8::from(accepted > 0);
        self.first_seen = (self.first_seen + 1).min(8);
        if paid >= 2 {
            self.both = ((self.both << 1) | u8::from(accepted >= 2)) & 63;
            self.both_seen = (self.both_seen + 1).min(6);
        }
        self.low = if paid == 1 {
            self.low.saturating_add(1)
        } else {
            0
        };
        self.last = paid as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_early_choice() {
        for bits in 0u8..64 {
            let mut s = Recent::default();
            for j in 0..6 {
                assert_eq!(s.choose(), 2);
                s.commit(2, if bits & (1 << j) != 0 { 2 } else { 1 });
            }
            assert_eq!(s.choose(), if bits.count_ones() >= 4 { 3 } else { 2 });
        }
    }
    #[test]
    fn probe_and_censor() {
        let mut s = Recent::default();
        for _ in 0..8 {
            s.commit(2, 0);
        }
        for _ in 0..8 {
            assert_eq!(s.choose(), 1);
            s.commit(1, 0);
        }
        assert_eq!(s.choose(), 2);
        s.commit(2, 2);
        for _ in 0..3 {
            s.commit(1, 1);
        }
        assert_eq!(s.both.count_ones(), 1);
    }
    #[test]
    fn no_jump_after_backoff() {
        let mut s = Recent::default();
        for _ in 0..6 {
            s.commit(2, 2);
        }
        assert_eq!(s.choose(), 3);
        s.commit(3, 0);
        for _ in 0..9 {
            let k = s.choose();
            assert!(k.abs_diff(s.last as usize) <= 1);
            s.commit(k, 0);
        }
        for _ in 0..40 {
            let k = s.choose();
            assert!(k.abs_diff(s.last as usize) <= 1);
            s.commit(k, k);
        }
        assert_eq!(s.choose(), 3);
    }
}
