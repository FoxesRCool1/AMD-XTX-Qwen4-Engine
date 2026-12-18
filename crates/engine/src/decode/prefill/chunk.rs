//! Choose the serving chunk on each load, after the decoder and draft shortlist are resident.

use super::*;

const LARGE: u32 = 2048;

fn is_xtx(name: &str) -> bool {
    let model = name.split_once(" (").map_or(name, |(model, _)| model);
    model.ends_with("RX 7900 XTX")
}

/// The largest batch that leaves the bits of its chunks on a ring of `hot` cells. The ring forms of the
/// attention do not pair the queries of the first 2,048 cells, the plain forms do: a batch that begins
/// there must end where its first chunk alone would also get the plain forms.
fn ring_batch(hot: u32) -> u32 {
    let first = 4 * TOP_BLOCKS + ATT_ROUND;
    crate::attn::shallow_limit(hot).saturating_sub(crate::attn::HOT_MIN + first)
}

/// The largest expert batch of [`LARGE`] chunks that fits the ring and the card.
fn server_batch(hot: u32, room: impl Fn(u32) -> bool) -> u32 {
    [BATCH_MAX, BATCH_MAX / 2]
        .into_iter()
        .find(|&b| b <= ring_batch(hot) && format::batch_for(b, LARGE) == b && room(b))
        .unwrap_or(LARGE)
}

fn server_chunk(name: &str, format: PrefillFormat, fits: impl FnOnce() -> bool) -> u32 {
    if is_xtx(name) && format == PrefillFormat::F16 && fits() {
        LARGE
    } else {
        1024
    }
}

impl Decoder<'_> {
    /// Mapped prefill inputs and positions, separate from the device scratch.
    pub fn prefill_bar_bytes(n: u32) -> u64 {
        PS_ROUND + 16 * u64::from(n / ATT_ROUND) + u64::from(n) * 2048 * 4
    }

    /// Only explicit overrides are known before loading a model.
    pub fn prefill_chunk() -> Option<u32> {
        format::configured_chunk()
    }

    pub fn preferred_chunk(name: &str) -> u32 {
        Self::prefill_chunk().unwrap_or_else(|| server_chunk(name, prefill_format(), || true))
    }

    /// Keep this scope alive from scratch allocation through decoder teardown.
    #[must_use]
    pub fn select_server_chunk(&self) -> impl Drop + use<> {
        self.select_planned_chunk(None)
    }

    /// Use the exact preflight choice for a budgeted load.
    pub fn select_planned_chunk(&self, planned: Option<u32>) -> impl Drop + use<> {
        self.select_with_headroom(planned, 0)
    }

    /// Reserve room for optional dynamic state before promoting the chunk.
    /// Placement and explicit overrides have already fixed their chunk.
    #[must_use]
    pub fn select_with_headroom(&self, planned: Option<u32>, private: u64) -> impl Drop + use<> {
        assert!(self.pf.is_none());
        let room = |chunk, batch| {
            let bytes = Self::prefill_batch_plan(self.ctx, chunk, batch).bytes();
            bytes
                .checked_add(private)
                .is_some_and(|need| fits(self.gpu, need, batch).unwrap_or(false))
        };
        let n = planned
            .or_else(format::configured_chunk)
            .unwrap_or_else(|| {
                server_chunk(&self.gpu.name, prefill_format(), || {
                    let fits = room(LARGE, LARGE);
                    if !fits {
                        eprintln!(
                            "engine: insufficient prefill budget for 2048 tokens, using 1024"
                        );
                    }
                    fits
                })
            });
        let hot = self.kv_hot().unwrap_or(self.ctx);
        let batch = match format::configured_batch() {
            Some(b) => format::batch_for(b.min(ring_batch(hot)), n),
            None if n == LARGE && is_xtx(&self.gpu.name) => server_batch(hot, |b| room(n, b)),
            None => n,
        };
        format::Load::start(n, batch)
    }
}

fn fits(gpu: &Gpu, scratch: u64, tokens: u32) -> Result<bool> {
    let device = gpu.budget(Heap::Device)?.free();
    let shared = gpu.heap_index(Heap::Bar)? == gpu.heap_index(Heap::Device)?;
    let bar = if shared {
        None
    } else {
        Some(gpu.budget(Heap::Bar)?.free())
    };
    Ok(has_room(scratch, tokens, device, bar))
}

// The token positions and host-written PLE rows live in BAR. With resizable BAR these
// can share the same heap as scratch. Always leave the allocator's device reserve.
fn has_room(scratch: u64, tokens: u32, device_free: u64, bar_free: Option<u64>) -> bool {
    let bar = Decoder::prefill_bar_bytes(tokens);
    let Some(device) = scratch.checked_add(gpu::DEVICE_KEEP) else {
        return false;
    };
    match bar_free {
        None => device
            .checked_add(bar)
            .is_some_and(|need| device_free >= need),
        Some(free) => device_free >= device && free >= bar,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_promote_xtx_f16_when_it_fits() {
        let xtx = "AMD Radeon RX 7900 XTX (RADV NAVI31)";
        assert_eq!(server_chunk(xtx, PrefillFormat::F16, || true), 2048);
        assert_eq!(server_chunk(xtx, PrefillFormat::F16, || false), 1024);
        for f in [PrefillFormat::Split, PrefillFormat::Dense] {
            assert_eq!(server_chunk(xtx, f, || unreachable!()), 1024);
        }
        for name in ["RX 7900 XT", "RX 7900 XTXM", "AMD Radeon AI PRO R9700"] {
            assert_eq!(
                server_chunk(name, PrefillFormat::F16, || unreachable!()),
                1024
            );
        }
    }

    #[test]
    fn batches_need_ring_and_memory() {
        // whichever format the process runs: without fused kernels there are none
        let full = format::batch_for(BATCH_MAX, LARGE);
        assert_eq!(server_batch(262144, |_| true), full);
        assert_eq!(server_batch(15360, |_| true), full);
        assert_eq!(server_batch(12288, |_| true), full.min(4096));
        assert_eq!(server_batch(4096, |_| true), LARGE);
        assert_eq!(server_batch(262144, |b| b <= 4096), full.min(4096));
        assert_eq!(server_batch(262144, |_| false), LARGE);
    }

    #[test]
    fn respect_both_heap_layouts_and_device_reserve() {
        let scratch = 420 << 20;
        let need = scratch + gpu::DEVICE_KEEP;
        let bar = Some(32 << 20);
        assert!(has_room(scratch, LARGE, need, bar));
        let private = 230 << 20;
        assert!(!has_room(scratch + private, LARGE, need, bar));
        assert!(has_room(scratch + private, LARGE, need + private, bar));
        assert!(!has_room(u64::MAX, LARGE, u64::MAX, None));
        assert!(!has_room(scratch, LARGE, need - 1, bar));
        assert!(!has_room(scratch, LARGE, need, Some(16 << 20)));
        assert!(!has_room(scratch, LARGE, need, None));
        assert!(has_room(scratch, LARGE, need + (32 << 20), None));
    }
}
