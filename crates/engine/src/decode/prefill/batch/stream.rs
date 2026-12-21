//! Keep the active jobs next to each other. Interleave independent
//! workgroups on one queue and fence each row-fragment transition.
use super::*;

const ROW: u64 = 1088;
const TILES: u32 = 8;
const FRAGMENT: u64 = 64 * ROW;
const SLAB: u64 = 256 * FRAGMENT;
const BANK: u64 = 2 * SLAB;
const DOWN_TILE: u64 = 256 * 288;
const DOWN_BANK: u64 = 256 * DOWN_TILE;
const _: () = {
    assert!(DOWN_BANK == 18 << 20 && DOWN_BANK < BANK);
    assert!(SLICE_COLS == 1024 && size_of::<DownArgs>() == 88);
};

// Two banks, each holding 64 rows of Gate and Up for all 256 experts.
// The Down fragments reuse this range after the final Gate/Up dispatch.
pub(super) const BYTES: u64 = 2 * BANK;
args!(FragmentArgs {
    wg: u64,
    wu: u64,
    w_stride: u64,
    items: u64,
    b: u64,
    h: u64,
    row_bytes: u32,
    k: u32,
    rows: u32,
    pad: u32,
    host_g: u64,
    host_u: u64,
    next_g: u64,
    next_u: u64,
    read_tile: u32,
    copy_tile: u32,
    compute: u32,
    reserved: u32,
});

args!(DownArgs {
    w: u64,
    stride: u64,
    items: u64,
    b: u64,
    c: u64,
    row: u32,
    k: u32,
    cols: u32,
    pad: u32,
    lo: u64,
    host: u64,
    next: u64,
    tile: u32,
    reserved: u32,
});

fn schedule(tiles: u32, mut record: impl FnMut(Option<u32>, Option<u32>)) {
    record(None, Some(0));
    for tile in 0..tiles {
        record(Some(tile), (tile + 1 < tiles).then_some(tile + 1));
    }
}

impl<'g> Decoder<'g> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pf_fragments(
        &self,
        r: &mut Recorder<'g>,
        k: &Kernels,
        w: &MoeW,
        s: &layout::ExpertS,
        items: u32,
        rows: u32,
        stage: u64,
        limit: u64,
        base: u32,
        last: bool,
    ) -> bool {
        const {
            assert!(FF == 512 && size_of::<FragmentArgs>() == 112);
        }
        if rows != 64
            || !w.gu_host
            || !w.down_host
            || (w.gate.stride, w.up.stride, w.down.stride)
                != (8 * FRAGMENT, 8 * FRAGMENT, 8 * DOWN_TILE)
            || (stage | w.gate.addr | w.up.addr | w.down.addr) & 15 != 0
            || stage.checked_add(BYTES).is_none_or(|end| end > limit)
        {
            return false;
        }
        let kernel = k.prefetch.as_ref().unwrap();
        let mut first = true;
        schedule(TILES, |read, copy| {
            if !first {
                r.barrier();
            }
            first = false;
            let read_tile = read.unwrap_or(0);
            let copy_tile = copy.unwrap_or(0);
            let from = stage + u64::from(read_tile % 2) * BANK;
            let to = stage + u64::from(copy_tile % 2) * BANK;
            let compute = u32::from(read.is_some());
            let prime = last && read == Some(TILES - 1);
            // The final GU reads the second bank, the first Down copy
            // writes less than the first bank. The next dispatch is fenced.
            if prime {
                assert_eq!(w.down.stride, 8 * DOWN_TILE);
                assert_eq!(w.down.addr & 15, 0);
                assert!(copy.is_none() && to == stage && from == stage + BANK);
            }
            let groups = compute
                + if prime {
                    9
                } else if copy.is_some() {
                    17
                } else {
                    0
                };
            r.dispatch(
                kernel,
                [groups, items, 1],
                &FragmentArgs {
                    wg: from,
                    wu: from + SLAB,
                    w_stride: FRAGMENT,
                    items: s.items,
                    b: s.x16p,
                    h: s.h16,
                    row_bytes: ROW as u32,
                    k: 2048,
                    rows: FF,
                    pad: base,
                    host_g: if prime { w.down.addr } else { w.gate.addr },
                    host_u: w.up.addr,
                    next_g: to,
                    next_u: to + SLAB,
                    read_tile,
                    copy_tile,
                    compute,
                    reserved: u32::from(prime),
                },
            );
        });
        true
    }
}

/// Complete a Down output slice. Disjoint
/// writes preserve the original pair stride and combine order. The first
/// combine does not touch either bank, so the preload survives.
#[allow(clippy::too_many_arguments)]
pub(super) fn down<'g>(
    r: &mut Recorder<'g>,
    k: &Kernels,
    w: &MoeW,
    s: &layout::ExpertS,
    items: u32,
    first: u32,
    stage: u64,
    cols: u32,
) {
    let kernel = k.chain.as_ref().unwrap();
    let rows = 256;
    let bank = |t: u32| stage + u64::from(t & 1) * DOWN_BANK;
    assert!(cols.is_multiple_of(rows));
    for part in 0..cols / rows {
        if part > 0 {
            r.barrier();
        }
        let tile = first / rows + part;
        let copy = tile + 1 < TILES;
        r.dispatch(
            kernel,
            [4 + if copy { 9 } else { 0 }, items, 1],
            &DownArgs {
                w: bank(tile),
                stride: DOWN_TILE,
                items: s.items,
                b: s.h16,
                c: s.x16p + u64::from(part * rows) * 4,
                row: 288,
                k: FF,
                cols,
                pad: 0,
                lo: 0,
                host: w.down.addr,
                next: bank(tile + 1),
                tile: tile + 1,
                reserved: 0,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefetch_reserve() {
        assert_eq!(BYTES, 68 << 20);
        for (ctx, hot) in [(524288, 90112), (1048576, 65536)] {
            let (a, _) = Prefill::plan(ctx, hot, 2048, 8192);
            let (_, end) = expert_s(0, 8192);
            assert_eq!(end % 16, 0);
            let fast = xtx::eligible(None, 2048, 8192);
            assert!(expert_bytes(8192, fast) <= a.res);
            if fast {
                assert!(end + BYTES <= a.res);
            }
        }
    }

    #[test]
    fn chain_copies_and_stores() {
        let mut seen = [false; 2048];
        for t in 0..TILES as usize {
            for mt in 0..4 {
                for col in 0..64 {
                    let output = (t / 4) * 1024 + (t % 4) * 256 + mt * 64 + col;
                    assert!(!std::mem::replace(&mut seen[output], true));
                }
            }
        }
        assert!(seen.into_iter().all(|x| x));
        assert_eq!(9 * 256 * 2 * 16, DOWN_TILE);
        assert_eq!(17 * 256 * 16, FRAGMENT);
    }
    #[test]
    fn prefetch_plan() {
        let mut active = [None; 2];
        let mut visited = [0; 8];
        schedule(TILES, |r, c| {
            if let Some(t) = r {
                assert_eq!(active[t as usize % 2].take(), Some(t));
                assert!(c.is_none_or(|x| x % 2 != t % 2));
                visited[t as usize] += 1;
            }
            if let Some(t) = c {
                assert_eq!(active[t as usize % 2].replace(t), None);
            }
        });
        assert_eq!(visited, [1; 8]);
        assert_eq!(active, [None; 2]);
    }
}
