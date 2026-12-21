//! Per-sequence KV capacity and ring sizing.

use super::{AttnCache, SLOTS_MIN, kv_slots};

/// Maximum number of independent text states. Verify still takes at most two.
pub const MAX_RESIDENT_SEQS: usize = 5;

/// A tiered cache must fit the largest prefill chunk before its first round attends.
pub const HOT_MIN: u32 = 4096;

/// Above 32,768 blocks the indexer dispatches whole 32,768-block slices.
/// This also guards direct library callers, independent of server limits.
fn supported(ctx: u32, q8: bool, seqs: usize) -> bool {
    if (3..=MAX_RESIDENT_SEQS).contains(&seqs) {
        return q8 && matches!(ctx, 32768 | 65536);
    }
    match ctx {
        1..=131072 | 262144 => matches!(seqs, 1 | 2),
        393216 | 524288 | 786432 | 1048576 => q8 && seqs == 1,
        _ => false,
    }
}

/// The ring is an explicit choice and may differ from the default for this context.
pub(crate) fn valid_layout(ctx: u32, hot: u32, q8: bool, seqs: usize) -> bool {
    supported(ctx, q8, seqs)
        && ((hot == ctx && ctx <= 262144)
            || ((HOT_MIN..ctx).contains(&hot) && hot.is_multiple_of(1024)))
}

/// Cells per K/V plane on the card for a context of `ctx` cells: `ctx` (every cell there), or the ring of
/// a tiered cache (TODO T2). Tiered above 131072: the ring takes what today's cache at 131072 with Q8_0
/// cells takes less the pooled keys, in steps of 4,096 cells. `KV_HOT=n` (tests): a ring of `n` cells at
/// any context above `n`. Zero signals an invalid geometry to the caller.
pub fn kv_hot(ctx: u32, q8: bool) -> u32 {
    if ctx > 1_048_576 {
        return 0;
    }
    let hot = match std::env::var("KV_HOT") {
        Ok(v) => v.parse().unwrap_or(0),
        Err(_) if ctx > 131072 => {
            // the slot cache (TODO T3) comes out of the same bytes; the ring then in steps of 1,024
            let slots = kv_slots(ctx, 0);
            let fixed = AttnCache::bytes_hot(ctx, q8, 0) + AttnCache::slot_bytes(ctx, q8, slots);
            let card = AttnCache::bytes(131072, true).saturating_sub(fixed);
            let step = if slots == 0 { 4096 } else { 1024 };
            (card / (2 * AttnCache::cell_bytes(q8)) / step * step) as u32
        }
        Err(_) => ctx,
    };
    if hot >= ctx {
        return ctx;
    }
    if hot >= HOT_MIN && hot.is_multiple_of(1024) {
        hot
    } else {
        0
    }
}

/// Slots per cache ([`kv_slots`]) when the card's cache bytes are shared by `seqs` resident sequences
/// (TODO MA2): the slots are shared out too, down to [`SLOTS_MIN`].
pub fn seq_slots(ctx: u32, hot: u32, seqs: usize) -> u32 {
    if !(1..=MAX_RESIDENT_SEQS).contains(&seqs) {
        return 0;
    }
    let n = kv_slots(ctx, hot);
    if n == 0 || seqs <= 1 {
        return n;
    }
    (n / (seqs as u32).next_power_of_two()).max(SLOTS_MIN)
}

/// (cells, cells per K/V plane on the card) of each of `seqs` resident sequences on the card bytes
/// one sequence's caches take at a context of `ctx` cells (TODO MA2; `seqs` = 1: `ctx` and
/// [`kv_hot`]). An untiered cache is divided: every sequence has `ctx / seqs` cells for one or two seats,
/// all on the card. A tiered cache keeps `ctx` cells per sequence in host memory; the rings share
/// what one ring and its slot cache take, less the pooled keys, the raw-key rings and the slot
/// blocks of the other sequences and their recurrent state (`state` bytes each), in steps of 1,024
/// cells. For three or more seats both sizes are explicit per-seat counts.
/// An impossible layout returns (0, 0), rejected before allocation.
pub fn seq_room(ctx: u32, q8: bool, seqs: usize, state: u64) -> (u32, u32) {
    if !supported(ctx, q8, seqs) {
        return (0, 0);
    }
    let hot = kv_hot(ctx, q8);
    if !valid_layout(ctx, hot, q8, seqs) {
        return (0, 0);
    }
    if seqs != 2 {
        return (ctx, hot);
    }
    let n = seqs as u64;
    if hot >= ctx {
        let each = ctx / (seqs as u32).next_power_of_two();
        return (each, each);
    }
    if std::env::var("KV_HOT").is_ok() {
        // tests: the ring that was asked for, for every sequence
        return (ctx, hot);
    }
    let cell = 2 * AttnCache::cell_bytes(q8);
    let fixed = AttnCache::bytes_hot(ctx, q8, 0);
    let one =
        AttnCache::bytes_hot(ctx, q8, hot) + AttnCache::slot_bytes(ctx, q8, kv_slots(ctx, hot));
    let slots = AttnCache::slot_bytes(ctx, q8, seq_slots(ctx, hot, seqs));
    // 11 caches share the bytes of the other sequences' state
    let left = one.saturating_sub(n * (fixed + slots) + (n - 1) * state.div_ceil(11));
    let each = (left / n / cell / 1024 * 1024) as u32;
    if each < HOT_MIN {
        return (0, 0);
    }
    (ctx, each.min(hot))
}
