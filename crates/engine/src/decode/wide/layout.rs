//! An independent BAR block for the tile headers, PLE inputs and sampler I/O.
//! The token IDs stay in the regular step header for the next MTP catch-up.
use super::*;

pub(super) const TILES: usize = MAX_VERIFY_COLS / MAX_COLS;
pub(super) const PLE: u64 = 256;
pub(super) const PARAMS: u64 = PLE + MAX_VERIFY_COLS as u64 * 2048 * 4;
pub(super) const OUT: u64 = PARAMS + MAX_VERIFY_COLS as u64 * STEP_WIN_PARAMS_STRIDE;
pub(super) const BAR: u64 = OUT + MAX_VERIFY_COLS as u64 * STEP_WIN_OUT_STRIDE;
pub(super) const RAW: u64 = 8 * 128 * 2;
pub(super) const ROW: u64 = 8192 * 4;

const _: () = {
    assert!(MAX_VERIFY_COLS.is_multiple_of(MAX_COLS));
    assert!(TILES as u64 * 16 <= PLE);
    assert!(STEP_WIN_TOK + MAX_VERIFY_COLS as u64 * 4 <= STEP_PLE);
    assert!(STEP_MTP_POS + (MAX_VERIFY_COLS - 1 + MAX_DRAFT) as u64 * 16 <= STEP_MTP_TOK);
    assert!(STEP_WIN_PARAMS_STRIDE >= size_of::<SampleParams>() as u64);
    assert!(STEP_WIN_OUT_STRIDE >= SampleOut::BYTES);
    // The W4 logits are idle during wide verification. Borrow them for the
    // residuals so checkpoint and MTP keep reading the same scratch buffer.
    assert!(2 * MAX_VERIFY_COLS as u64 * ROW <= MAX_COLS as u64 * N_VOCAB as u64 * 4);
    assert!(GdnState::BYTES >= WIN_BYTES);
};

pub(super) struct Layout {
    pub mixed: u64,
    pub out: u64,
    pub inj: [u64; 2],
    pub logits: u64,
    pub cand: u64,
    pub shadow: u64,
    pub rings: [u64; TILES],
    pub ple: [u64; TILES - 1],
    pub stores: [Vec<Option<GdnStore>>; TILES - 1],
}

impl Layout {
    pub fn new(base: u64) -> (Self, u64) {
        let mut next = base;
        let mut take = |n: u64| {
            let at = next;
            next += n.next_multiple_of(gpu::ALIGN);
            at
        };
        let cols = MAX_VERIFY_COLS as u64;
        let layout = Self {
            mixed: take(cols * 2048 * 4),
            out: take(cols * 2048 * 4),
            inj: std::array::from_fn(|_| take(cols * 16)),
            logits: take(cols * N_VOCAB as u64 * 4),
            cand: take(cols * cand_bytes(N_VOCAB)),
            shadow: take(GdnState::BYTES),
            rings: std::array::from_fn(|_| take((N_LAYER / 4) as u64 * RAW)),
            ple: std::array::from_fn(|_| take(STORE_BYTES)),
            stores: std::array::from_fn(|_| {
                (0..N_LAYER)
                    .map(|i| {
                        (!is_attn(i)).then(|| GdnStore {
                            raw: take(GdnStore::BYTES[0]),
                            qkv: take(GdnStore::BYTES[1]),
                            ba: take(GdnStore::BYTES[2]),
                        })
                    })
                    .collect()
            }),
        };
        (layout, next - base)
    }
}

/// A tile header has position at word 0 and the previous tile's
/// accepted column count at word 2, just like the normal step header.
pub(super) fn headers(b: &mut [u8], pos: u32, n: usize, flushing: bool) {
    for (tile, (first, count)) in tiles(n).enumerate() {
        let off = tile * 16;
        b[off..off + 4].copy_from_slice(&(pos + first as u32).to_le_bytes());
        let commit = if flushing {
            count
        } else if tile == 0 {
            0
        } else {
            MAX_COLS
        };
        b[off + 8..off + 12].copy_from_slice(&(commit as u32).to_le_bytes());
    }
}

pub(super) fn tiles(n: usize) -> impl Iterator<Item = (usize, usize)> {
    (0..n)
        .step_by(MAX_COLS)
        .map(move |first| (first, (n - first).min(MAX_COLS)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_storage_is_disjoint_and_bounded() {
        let base = 1u64 << 33;
        let (w, bytes) = Layout::new(base);
        let mut spans = Vec::new();
        let mut span = |address: u64, length: u64| {
            assert!(address.is_multiple_of(gpu::ALIGN));
            assert!(address >= base && address + length <= base + bytes);
            spans.push((address, address + length));
        };
        let n = MAX_VERIFY_COLS as u64;
        span(w.mixed, n * 2048 * 4);
        span(w.out, n * 2048 * 4);
        for address in w.inj {
            span(address, n * 16);
        }
        span(w.logits, n * N_VOCAB as u64 * 4);
        span(w.cand, n * cand_bytes(N_VOCAB));
        span(w.shadow, GdnState::BYTES);
        for address in w.rings {
            span(address, (N_LAYER / 4) as u64 * RAW);
        }
        for address in w.ple {
            span(address, STORE_BYTES);
        }
        for stores in w.stores {
            for (il, store) in stores.into_iter().enumerate() {
                assert_eq!(store.is_none(), is_attn(il));
                if let Some(s) = store {
                    for (address, len) in [s.raw, s.qkv, s.ba].into_iter().zip(GdnStore::BYTES) {
                        span(address, len);
                    }
                }
            }
        }
        spans.sort_unstable();
        assert!(spans.windows(2).all(|s| s[0].1 <= s[1].0));
        assert_eq!(spans.last().unwrap().1, base + bytes);
        assert_eq!(wide_verify_bytes(), (bytes, BAR));
        println!("wide verify adds {bytes} device and {BAR} BAR bytes");
    }

    #[test]
    fn wide_headers_and_raw_keys_survive_every_rollback_at_the_last_slot() {
        let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        for width in 1..=MAX_VERIFY_COLS {
            for end in 1_048_573..=1_048_576 {
                let pos = end - width;
                let mut b = [0xffu8; PLE as usize];
                headers(&mut b, pos as u32, width, false);
                let mut ring = [usize::MAX; 8];
                for i in pos - 8..pos {
                    ring[i % 8] = i;
                }
                let mut images = vec![];
                for (tile, (first, count)) in tiles(width).enumerate() {
                    let step = word(&b, 16 * tile) as usize;
                    assert_eq!(step, pos + first);
                    assert_eq!(word(&b, 16 * tile + 8), if tile == 0 { 0 } else { 4 });
                    assert!(count <= MAX_COLS && step + count <= end);
                    for i in step..step + count {
                        ring[i % 8] = i;
                    }
                    images.push(ring);
                }
                for n in 0..=width {
                    headers(&mut b, pos as u32, n, true);
                    let replayed = (0..n.div_ceil(MAX_COLS))
                        .map(|t| word(&b, t * 16 + 8) as usize)
                        .inspect(|c| assert!((1..=MAX_COLS).contains(c)))
                        .sum::<usize>();
                    assert_eq!(replayed, n);
                    let image = images[n.saturating_sub(1) / MAX_COLS];
                    let next = pos + n;
                    for i in (next / 4 * 4)..next {
                        assert_eq!(image[i % 8], i);
                    }
                    if next < end {
                        let depth = MAX_DRAFT.min(end - next);
                        let slots = n.saturating_sub(1) + depth;
                        assert!(STEP_MTP_POS + slots as u64 * 16 <= STEP_MTP_TOK);
                    }
                }
                assert!(output(width - 1) + SampleOut::BYTES as usize <= BAR as usize);
            }
        }
    }
}
