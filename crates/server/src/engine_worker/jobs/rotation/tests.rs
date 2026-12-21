use super::*;
use Phase::*;

#[test]
fn three_rotate_cancel_and_reuse() {
    let mut r = Rotation::default();
    for i in 0..3 {
        r.push(i, Rounds);
    }
    for expected in [[0, 1], [2, 0], [1, 2]] {
        assert_eq!(r.next().unwrap().seats(), expected);
        for i in expected {
            r.push(i, Rounds);
        }
    }
    assert_eq!(r.next().unwrap().seats(), [0, 1]);
    r.push(0, Done);
    r.push(1, Rounds);
    r.push(0, Prompt);
    assert_eq!(r.next().unwrap().seats(), [0]);
    r.push(0, Rounds);
    assert_eq!(r.next().unwrap().seats(), [2, 1]);
    assert_eq!(r.next().unwrap().seats(), [0]);
    assert!(r.next().is_none());
}

#[test]
fn steady_share_and_maximum_gap() {
    for n in [1_usize, 2, 3, 4, 5, 8] {
        let mut r = Rotation::default();
        let mut hits = vec![0; n];
        let mut last = vec![0; n];
        for i in 0..n {
            r.push(i, Rounds);
        }
        for round in 1..=100 * n {
            let t = r.next().unwrap();
            assert!(!t.prefill);
            for (j, &i) in t.seats().iter().enumerate() {
                assert_eq!(i, (2 * (round - 1) + j) % n);
                assert!(round - last[i] <= n.div_ceil(2));
                last[i] = round;
                hits[i] += 1;
                r.push(i, Rounds);
            }
        }
        assert!(hits.iter().all(|&x| x == 100 * n.min(2)));
    }
}

#[test]
fn seeded_arrival_prefill_cancel_and_drain() {
    for n in [1_usize, 2, 3, 4, 5, 8] {
        let mut state = 0x5eeda37_u64 + n as u64;
        let mut draw = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            state >> 32
        };
        let mut r = Rotation::default();
        let mut pending = VecDeque::new();
        let mut slots = vec![None; n];
        let mut seen = std::collections::HashSet::new();
        let mut next = 0;
        let mut last = 0;
        for step in 0..10000 {
            if step < 9800 && pending.len() < 8 && draw() % 3 != 0 {
                next += 1;
                pending.push_back(next);
            }
            if !pending.is_empty() && draw() % 11 == 0 {
                let index = draw() as usize % pending.len();
                assert!(seen.insert(pending.remove(index).unwrap()));
            }
            for (i, s) in slots.iter_mut().enumerate() {
                if s.is_none()
                    && let Some(id) = pending.pop_front()
                {
                    assert!(id > last);
                    last = id;
                    *s = Some((id, Prompt));
                    r.push(i, Prompt);
                }
            }
            if let Some(t) = r.next() {
                assert!(t.seats().len() <= 2);
                for &i in t.seats() {
                    let (id, phase) = slots[i].take().unwrap();
                    assert_eq!(t.prefill, phase == Prompt);
                    if step >= 9800 || draw() % 5 == 0 {
                        assert!(seen.insert(id));
                        r.push(i, Done);
                    } else {
                        let after = if phase == Prompt && draw() % 3 == 0 {
                            Prompt
                        } else {
                            Rounds
                        };
                        slots[i] = Some((id, after));
                        r.push(i, after);
                    }
                }
            }
            let active = slots.iter().flatten().count();
            let queued = r
                .ready
                .iter()
                .chain(&r.prompts)
                .copied()
                .collect::<std::collections::HashSet<_>>();
            assert_eq!(queued.len(), active);
            assert_eq!(r.ready.len() + r.prompts.len(), active);
            assert_eq!(seen.len() + active + pending.len(), next);
            for (i, s) in slots.iter().enumerate() {
                assert_eq!(s.is_some(), queued.contains(&i));
            }
        }
        assert_eq!(seen.len(), next);
    }
}
