//! Keep the 16K expert sort while reusing the gather buffer.
//! A job is owned by the window containing its first pair, including
//! jobs which straddle a boundary. Gather 128 more pairs for this tail.
use super::*;

pub(super) fn partitions(batch: u32) -> u32 {
    if batch > 8192 { 2 } else { 1 }
}
pub(super) fn width(parts: u32) -> u32 {
    135168 / parts
}
pub(super) fn columns(batch: u32, parts: u32) -> u32 {
    debug_assert_eq!(partitions(batch), parts);
    SLICE_COLS / parts
}
pub(super) fn capacity(pairs: u32, parts: u32) -> u32 {
    if parts == 1 {
        pairs
    } else {
        pairs.min(width(parts) + 128)
    }
}
fn ranges(pairs: u32, parts: u32) -> impl Iterator<Item = (u32, u32)> {
    (0..pairs)
        .step_by(width(parts) as usize)
        .map(move |start| (start, capacity(pairs - start, parts)))
}

args!(WindowArgs {
    wg: u64,
    wu: u64,
    w_stride: u64,
    items: u64,
    b: u64,
    h: u64,
    row_bytes: u32,
    k: u32,
    rows: u32,
    base: u32,
});

#[allow(clippy::too_many_arguments)]
pub(super) fn record<'g>(
    decoder: &Decoder<'g>,
    r: &mut Recorder<'g>,
    k: &Kernels,
    w: &MoeW,
    wide: &Wide,
    s: &layout::ExpertS,
    pairs: u32,
    items: u32,
    parts: u32,
    stage: u64,
    limit: u64,
) -> bool {
    let mut streamed = None;
    for (start, count) in ranges(pairs, parts) {
        if start != 0 {
            r.barrier();
        }
        r.phase("moe_gather");
        r.dispatch(
            &k.gather,
            [count / 2, 1, 1],
            &Gather16Args {
                x: wide.x16,
                slot_of_pair: s.slot_of_pair + u64::from(start) * 4,
                dst: s.x16p,
                pairs: count,
                kg: 128,
            },
        );
        r.barrier();
        r.phase("moe_gate_up");
        let last = start + width(parts) >= pairs;
        let active = k.prefetch.is_some()
            && decoder.pf_fragments(r, k, w, s, items, 64, stage, limit, start, last);
        assert_eq!(*streamed.get_or_insert(active), active);
        if active {
            static LOG: std::sync::Once = std::sync::Once::new();
            LOG.call_once(|| eprintln!("engine: wide streaming active parts={parts}"));
            continue;
        }
        r.dispatch(
            &k.gate_up,
            [FF / 64, items, 1],
            &WindowArgs {
                wg: w.gate.addr,
                wu: w.up.addr,
                w_stride: w.gate.stride,
                items: s.items,
                b: s.x16p,
                h: s.h16,
                row_bytes: w.gate.ty.row_bytes(2048) as u32,
                k: 2048,
                rows: FF,
                base: start,
            },
        );
    }
    streamed.unwrap_or(false)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_windows() {
        let pairs = max_pairs(16384);
        assert!(pairs <= 135168);
        for parts in [partitions(16384)] {
            let ranges = ranges(pairs, parts).collect::<Vec<_>>();
            assert_eq!(ranges.len(), parts as usize);
            let cap = capacity(pairs, parts);
            assert!(cap >= width(parts) + 128);
            for (base, len) in &ranges {
                assert!(base.is_multiple_of(64) && len.is_multiple_of(64));
                assert!(len / 2 <= 65535 && *len <= cap && base + len <= pairs);
            }
            for first in (0..pairs).step_by(16) {
                for n in (16..=128u32.min(pairs - first)).step_by(16) {
                    let mut owners = 0;
                    for &(base, count) in &ranges {
                        if first < base || first - base >= width(parts) {
                            continue;
                        }
                        owners += 1;
                        assert!(first + n <= base + count);
                        for q in [first, first + n - 1] {
                            for k in [0, 127] {
                                let address = |i: u32| ((i / 64 * 128 + k) * 64 + i % 64) * 32;
                                assert_eq!(address(q), base * 4096 + address(q - base));
                            }
                        }
                    }
                    assert_eq!(owners, 1);
                }
            }
        }
    }
}
