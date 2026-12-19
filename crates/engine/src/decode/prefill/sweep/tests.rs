use super::*;
const CTX: u32 = 524288;
const HOT: u32 = 90112;
const STEP: u32 = 8192;

#[test]
fn explicit_pages_are_strict() {
    use layout::options;
    assert_eq!(options(None, Some("440")).unwrap(), None);
    assert_eq!(
        options(Some("pinned"), None).unwrap(),
        Some((true, 280, false))
    );
    assert_eq!(
        options(Some("pinned"), Some("440")).unwrap(),
        Some((true, 440, false))
    );
    for pages in ["", "0", "439", "441", "-1", "280 "] {
        assert!(options(Some("pinned"), Some(pages)).is_err());
    }
    assert!(options(Some("plain"), Some("440")).is_err());
}

#[test]
fn exact_fit_and_poisoned_neighbor() {
    let a = Layout::new(CTX, HOT, 440).unwrap();
    let b = Layout::new(CTX, HOT, 280).unwrap();
    assert_eq!((a.bytes, a.rings), (b.bytes, b.rings));
    assert_eq!(a.plane, 490_209_280);
    assert_eq!(2 * a.plane, a.rings);
    let at = Window::plan(HOT - STEP, HOT, HOT - STEP, true, 440).unwrap();
    assert_eq!(at.pin, HOT);
    let last = u64::from(at.physical(HOT - 1, 9) + 1) * CELL;
    assert_eq!(last + a.plane, a.rings);
    let next = Window::plan(HOT, HOT + STEP, HOT, true, 440).unwrap();
    assert_eq!(next.pin, 43 * PAGE);
    assert_eq!(next.physical(HOT + STEP - 1, 9) + 1, 435 * PAGE);
    assert_eq!(HOT - next.pin, PAGE);
    for gap in [1, 2 * layout::PAGE_BYTES] {
        assert!(a.validate(0, a.plane, a.rings - gap, a.bytes).is_err());
    }
    for v in [a.plane - 256, a.plane + 256, u64::MAX] {
        assert!(a.validate(0, v, a.rings, a.bytes).is_err());
    }
    assert!(a.validate(1, a.plane, a.rings, a.bytes).is_err());
    assert!(
        a.validate(u64::MAX - 255, a.plane, a.rings, a.bytes)
            .is_err()
    );
    assert!(Layout::new(CTX, HOT - 1024, 440).is_err());
    assert_eq!(a.moves().count(), 9);
    // Test adapter for the last V store. A one-cell shift writes the
    // adjacent indexer tag. No guard space is taken from the actual arena.
    let check = |v| {
        let mut tags = [0xaau8, 0xbb];
        let byte = v + last - CELL;
        tags[((byte - (a.rings - CELL)) / CELL) as usize] = 0xcc;
        tags == [0xcc, 0xbb]
    };
    assert!(check(a.plane));
    assert!(!check(a.plane + CELL));
}

fn verify(n: u32, pages: u32, pinned: bool, merge: bool) -> u64 {
    let mut at = 0;
    let mut prev = 0;
    let mut sum = 0;
    let mut shrink = None;
    let mut chunks = 0;
    let mut seed = 123u32;
    while at < n {
        let end = if merge && at == 491520 {
            n
        } else {
            n.min(at + STEP)
        };
        let w = Window::plan(at, end, prev, pinned, pages).unwrap();
        if w.pin < prev && shrink.is_none() {
            shrink = Some(at);
        }
        chunks += (end - at).div_ceil(PAGE);
        let mut used = vec![false; pages as usize];
        for i in 0..LAYERS {
            for pos in (0..end).step_by(PAGE as usize) {
                let idx = (w.physical(pos, i) / PAGE) as usize;
                assert_eq!(used[idx], i > 0 && pos >= w.pin);
                used[idx] = true;
                if pos < at.min(w.pin) {
                    assert_eq!(
                        idx,
                        (Window { pin: prev, ..w }.physical(pos, i) / PAGE) as usize
                    );
                }
            }
            for _ in 0..10 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let pos = seed % end;
                let shader = if pos < w.pin {
                    (((pos >> 11) * 10 + i) << 11) + (pos & 2047)
                } else {
                    pos + 9 * w.pin
                };
                assert_eq!(w.physical(pos, i), shader);
                assert!(shader < pages * PAGE);
            }
        }
        let bytes = u64::from(at.saturating_sub(w.pin)) * 2 * CELL;
        if pinned && end == 499712 && !merge {
            assert_eq!(bytes, if pages == 280 { 525860864 } else { 487981056 });
        }
        sum += bytes;
        at = end;
        prev = w.pin;
    }
    assert_eq!(chunks, n.div_ceil(PAGE));
    if pinned && n == 499999 {
        assert_eq!(
            (shrink, prev),
            if pages == 280 {
                (Some(57344), 6144)
            } else {
                (Some(90112), 43008)
            }
        );
    }
    (sum + u64::from(n + n.min(HOT)) * 2 * CELL) * 10
}

#[test]
fn layout() {
    for pages in [280, 440] {
        for n in [
            0u32, 1, 2048, 8192, 57344, 65536, 90112, 98304, 262144, 499712, 499999, 500000, 524288,
        ] {
            for end in n.saturating_sub(1)..=(n + 1).min(CTX) {
                verify(end, pages, true, false);
            }
        }
        assert_eq!(verify(499999, pages, false, false), 174963271040);
        let sums = [
            verify(499999, pages, true, false),
            verify(CTX, pages, true, false),
            verify(499999, pages, true, true),
        ];
        assert_eq!(
            sums,
            if pages == 280 {
                [154575021440, 165868994560, 149227283840]
            } else {
                [133696562560, 144210657280, 128727623040]
            }
        );
    }
    for (p, e, cap) in [
        (0, 0, 440),
        (0, 1048577, 440),
        (0, 499999, 244),
        (PAGE, PAGE + 1, 440),
    ] {
        assert!(Window::plan(p, e, 0, true, cap).is_none());
    }
}

#[test]
fn bounded_handoff_is_on_a_full_batch() {
    for pages in [256, 280] {
        assert_eq!(
            layout::options(Some("bounded"), Some(&pages.to_string())).unwrap(),
            Some((true, pages, true))
        );
        for ctx in [786432, 1048576] {
            let plan = Layout::for_mode(ctx, 65536, pages, true).unwrap();
            assert!(Layout::new(ctx, 65536, pages).is_err());
            assert!(2 * plan.plane <= plan.rings);
            assert_eq!(plan.moves().count(), 9);
            let mut pin = 0;
            let limit = pages * PAGE;
            for start in (0..limit).step_by(STEP as usize) {
                let w = Window::plan(start, start + STEP, pin, true, pages).unwrap();
                for layer in 0..LAYERS {
                    for pos in [0, start, w.end - 1] {
                        assert!(w.physical(pos, layer) < limit);
                    }
                }
                pin = w.pin;
            }
            assert_eq!(pin, 0);
            assert!(Window::plan(limit, limit + 1, pin, true, pages).is_none());
        }
    }
    assert!(Layout::for_mode(1048576, 59392, 280, true).is_err());
    assert!(Layout::for_mode(1048576, 65536, 440, true).is_err());
    for p in [None, Some("0"), Some("32"), Some("440")] {
        assert!(layout::options(Some("bounded"), p).is_err());
    }
}
