//! Submission trace (TODO DC1). With `PF_TRACE=1` the decoder writes one line on stderr per prefill
//! chunk, per state checkpoint and per change of the tiered cache's kernel form (any submission that
//! crosses the shallow limit), so that a deep prefill can be laid beside `journalctl -k -o
//! short-monotonic`:
//!
//! ```text
//! pf_trace <kind> t=<start> end=<end> unix=<start> wall=<ms> gap=<ms> key=value … [!]
//! ```
//!
//! `t` / `end` are `CLOCK_MONOTONIC` seconds (the journal's monotonic clock), `unix` the wall clock at
//! the start. `gap` = ms from the end of the previous traced event to this start (host work between
//! submissions, or idle time between requests). Kinds and their fields (ms unless named otherwise):
//!
//! - `chunk`: `pos`, `n` real tokens, `pad` tokens run, `form` (`plain` untiered, `shallow` / `ring` the
//!   tiered cache's kernel forms), `mtp`, `flush` (the open window's commit), `tier` (ring ↔ host copies
//!   and slot-map clears), `refill` / `mirror` cells copied host → ring / ring → host, `flip` (re-recording
//!   at a form change, also inside `tier`), `rec` (recording the chunk's commands), `submit` and `wait`
//!   (`gpu::HostClock` of the chunk's own submission: the GPU's execution as the host sees it is `wait`).
//!   `stage_area`, `stage_slots` describe the available workspace. With PF_STAGE_STATS=1,
//!   `stage_claims` lists unique cold blocks per staged trunk attention layer and `stage_overflow`
//!   totals the blocks that did not fit. An overflow block can cause many host reads.
//! - `stage`: opt-in PF_STAGE_STATS diagnostics per layer. Full cold blocks are counted once
//!   in `unique` and per query in `requests`. Each occurrence of an unstaged block contributes
//!   to `fallback`. Additional partially cold cells contribute to `mixed_cells`. Logical bytes
//!   count Q8 payload only. PF_STAGE_PROBE=1 also checks K/V host branches in the ring shader.
//! - `ckpt`: `len` (the checkpoint's position), `held` (checkpoints before it);
//! - `flip`: `pos`, `n`, `group` (0 trunk caches, 1 MTP cache), `to` (the new form).
//!
//! With PF_RF=span, every prefill submission produces a GPU `rf` total and disjoint
//! `rf_phase` ranges. PF_RF=detail records selected submissions, adding one `rf_op`
//! per dispatch, copy, fill and closing stamp. PF_RF_AT overrides the sample
//! with a comma-separated list of exact chunk starts. Leave PF_DC3_TIMING off.
//! The query pool is reset in the command buffer. All stamps use ALL_COMMANDS,
//! check availability after its fence and account for the queue's valid bit width.
//! GPU nanoseconds include possible waits on earlier work. Compute barriers are
//! counted separately from the closing host barrier. GPU and CPU clocks are uncalibrated.
//! `bar_write_us` covers the mapped token IDs and PLE copy. `rf_gather` reports
//! CPU n-gram preparation for all prompt chunks on a separate host timeline.
//! Its elapsed time can overlap the preceding GPU chunk. The position refers
//! to the upcoming chunk. `rf_moe` reports pair counts including and excluding dummy
//! rows on sampled detail chunks. Only counts are emitted. Detail also reports a
//! SPIR-V FNV-1a key, specialization values, dispatch shape, subgroup width and
//! local size (zeros if unknown). For dense products `mnk` gives logical output
//! rows, submitted token columns and reduction length before GEMM tile padding.
//! Weight decoders use zero token columns. `planes` counts the actual output
//! planes of the dense decode, pack and routed gather, or zero when unspecified.
//!
//! A line ends in ` !` when its host part — `wall − wait` of a chunk, the whole event otherwise — is
//! 100 ms or more.

use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Whether `PF_TRACE=1` (read once).
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("PF_TRACE").is_ok_and(|v| v == "1"))
}

/// Only the opt-in RF passes read clocks inside CPU PLE preparation.
pub(crate) fn rf_gather() -> bool {
    static RF: OnceLock<bool> = OnceLock::new();
    on() && *RF.get_or_init(|| matches!(std::env::var("PF_RF").as_deref(), Ok("span" | "detail")))
}

#[cfg(target_os = "linux")]
#[repr(C)]
struct Timespec {
    sec: i64,
    nsec: i64,
}

#[cfg(target_os = "linux")]
unsafe extern "C" {
    fn clock_gettime(clock: i32, ts: *mut Timespec) -> i32;
}

#[cfg(not(target_os = "linux"))]
pub fn mono() -> f64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f64()
}

/// Seconds of `CLOCK_MONOTONIC`.
#[cfg(target_os = "linux")]
pub fn mono() -> f64 {
    const CLOCK_MONOTONIC: i32 = 1;
    let mut ts = Timespec { sec: 0, nsec: 0 };
    // SAFETY: the C library's clock_gettime with a valid out pointer (x86_64 Linux: two i64 fields)
    unsafe { clock_gettime(CLOCK_MONOTONIC, &mut ts) };
    ts.sec as f64 + ts.nsec as f64 * 1e-9
}

/// End of the last traced event (monotonic seconds; 0 = none yet).
static LAST_END: Mutex<f64> = Mutex::new(0.0);

/// Writes the line of an event that ran from `t0` ([`mono`]) until now. `host_ms`: its part outside
/// the GPU wait, which marks the line from 100 ms.
pub fn emit(kind: &str, t0: f64, fields: &str, host_ms: f64) {
    let t1 = mono();
    let gap = {
        let mut last = LAST_END.lock().unwrap();
        let gap = if *last > 0.0 {
            ((t0 - *last) * 1e3).max(0.0)
        } else {
            0.0
        };
        *last = last.max(t1);
        gap
    };
    let unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
        - (t1 - t0);
    let mark = if host_ms >= 100.0 { " !" } else { "" };
    eprintln!(
        "pf_trace {kind} t={t0:.6} end={t1:.6} unix={unix:.6} wall={:.2} gap={gap:.1} {fields}{mark}",
        (t1 - t0) * 1e3
    );
}

/// What the tiered cache's bookkeeping did, summed over the decoder's life
/// ([`super::Decoder::tier_acc`]); a chunk or a request reports the difference across its own call.
#[derive(Clone, Copy, Default, Debug)]
pub struct Acc {
    /// Seconds in `tier_before` (copies, slot-map clears, re-recording at a form change).
    pub tier_s: f64,
    /// Form changes (shallow ↔ ring) and their seconds of re-recording (part of `tier_s`).
    pub flips: u64,
    pub flip_s: f64,
    /// Cells copied host → ring and ring → host.
    pub refill: u64,
    pub mirror: u64,
    /// Slots given out (blocks promoted) per group (trunk caches, MTP cache) before the last clear
    /// of each group's slot maps; [`super::Decoder::slot_promotions`] adds the current counters.
    pub promoted: [u64; 2],
}
