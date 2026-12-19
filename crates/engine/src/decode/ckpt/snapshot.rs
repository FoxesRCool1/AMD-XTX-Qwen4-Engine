//! A fixed layout for one settled text checkpoint. Neither addresses nor buffer
//! lengths come from disk. Copy only complete pooled keys. The raw ring in
//! ckpt_parts rebuilds the open block when it closes.
use super::*;
use std::ops::Range;

impl Decoder<'_> {
    /// Size of a text snapshot on this decoder, including the MTP cache.
    /// No vision positions, multiple seats, or uninitialized raw ring entries.
    pub fn snapshot_bytes(&self, len: u32) -> Option<u64> {
        self.snapshot_range_bytes(0..len)
    }

    /// The recurrent state and raw indexer rings replace their predecessors.
    /// K/V append logical cells, pooled keys append only newly closed groups.
    pub fn snapshot_range_bytes(&self, span: Range<u32>) -> Option<u64> {
        let len = span.end;
        if span.is_empty()
            || self.vision()
            || self.seq_count() != 1
            || !(8..self.ctx).contains(&len)
        {
            return None;
        }
        let cells = u64::from(len - span.start) * AttnCache::cell_bytes(self.kv_q8);
        let pooled = u64::from(len / 4 - span.start / 4) * 256;
        Some(self.checkpoint_bytes() + (2 * cells + pooled) * self.caches.len() as u64)
    }

    /// One staging allocation for the checkpoint and device-only planes.
    /// Tiered K/V already has a coherent, mapped logical mirror. Never try
    /// to allocate the entire file as a single Vulkan buffer.
    fn snapshot_planes(&self, span: &Range<u32>) -> Vec<(&Buffer, u64, u64)> {
        let c = self.cache_layout();
        let cell = AttnCache::cell_bytes(self.kv_q8);
        let start = u64::from(span.start) * cell;
        let cells = u64::from(span.end - span.start) * cell;
        let mut parts = Vec::with_capacity(3 * self.caches.len());
        for cache in &self.caches {
            if !c.tiered() {
                parts.extend([(cache, c.k() + start, cells), (cache, c.v() + start, cells)]);
            }
            let pooled = u64::from(span.end / 4 - span.start / 4) * 256;
            if pooled > 0 {
                parts.push((cache, c.pooled() + u64::from(span.start / 4) * 256, pooled));
            }
        }
        parts
    }

    fn snapshot_sections<'a>(
        &'a mut self,
        buf: &'a mut Buffer,
        span: &Range<u32>,
    ) -> Vec<&'a mut [u8]> {
        // SAFETY: the single worker has waited for the preceding submission.
        // No GPU work can use the staging buffer or mirrors during the callback.
        let mut parts = vec![unsafe { buf.bytes_mut() }];
        let c = self.cache_layout();
        if c.tiered() {
            let cell = AttnCache::cell_bytes(self.kv_q8) as usize;
            let bytes = span.start as usize * cell..span.end as usize * cell;
            for host in &mut self.hosts {
                // SAFETY: same exclusive access as for the staging buffer.
                let (k, v) = unsafe { host.bytes_mut() }.split_at_mut(c.hv() as usize);
                parts.extend([
                    &mut k[c.hk() as usize..][bytes.clone()],
                    &mut v[bytes.clone()],
                ]);
            }
        }
        parts
    }

    pub fn snapshot_staging_bytes(&self, span: Range<u32>) -> Option<u64> {
        self.snapshot_range_bytes(span.clone())?;
        self.snapshot_planes(&span)
            .iter()
            .try_fold(self.checkpoint_bytes(), |n, p| n.checked_add(p.2))
            .filter(|&n| n <= gpu::ARENA_MAX)
    }

    /// Only a host allocation refusal is a safe miss. Copy errors must reach
    /// the worker's stop path, even when the file is optional.
    fn stage_snapshot(
        &mut self,
        span: Range<u32>,
        f: impl FnOnce(&mut Self, &mut Buffer) -> Result<bool>,
    ) -> Result<bool> {
        let Some(n) = self.snapshot_staging_bytes(span) else {
            return Ok(false);
        };
        let alloc = self
            .cache_room(n, HOST_KEEP, false)
            .and_then(|_| self.cache_buffer(n));
        let mut buf = match alloc {
            Ok(b) => b,
            Err(gpu::Error::OutOfBudget {
                heap: Heap::Host, ..
            }) => return Ok(false),
            Err(e) => return Err(e),
        };
        let result = f(self, &mut buf);
        self.free_cache(buf);
        result
    }

    pub(crate) fn export_snapshot(
        &mut self,
        span: Range<u32>,
        write: impl FnOnce(&[&[u8]], u64) -> bool,
    ) -> Result<bool> {
        if self.sweeping() {
            return Ok(false);
        }
        let len = span.end;
        let Some(i) = self
            .slots
            .iter()
            .position(|s| s.len == len && s.h_src == HSrc::Plain { next: len } && s.mtp_pos == len)
        else {
            return Ok(false);
        };
        self.stage_snapshot(span.clone(), |dec, buf| {
            let mirrored = if dec.kv_hot < dec.ctx {
                dec.tier_sync(len)?
            } else {
                0
            };
            let state = &dec.slots[i].buf;
            dec.gpu.once(|r| {
                r.copy(state, 0, buf, 0, state.size);
                let mut at = state.size;
                for (src, offset, n) in dec.snapshot_planes(&span) {
                    r.copy(src, offset, buf, at, n);
                    at += n;
                }
                assert_eq!(at, buf.size);
            })?;
            let parts = dec.snapshot_sections(buf, &span);
            Ok(write(
                &parts.iter().map(|p| &**p).collect::<Vec<_>>(),
                mirrored,
            ))
        })
    }

    pub(crate) fn import_snapshot(
        &mut self,
        span: Range<u32>,
        read: impl FnOnce(&mut [&mut [u8]]) -> bool,
    ) -> Result<bool> {
        self.stage_snapshot(span.clone(), |dec, buf| {
            // Until the second hash passes the mirrors remain inactive.
            if !read(&mut dec.snapshot_sections(buf, &span)) {
                return Ok(false);
            }
            dec.gpu.once(|r| {
                let mut at = 0;
                for (dst, offset, n) in dec
                    .ckpt_parts()
                    .into_iter()
                    .chain(dec.snapshot_planes(&span))
                {
                    r.copy(buf, at, dst, offset, n);
                    at += n;
                }
                assert_eq!(at, buf.size);
            })?;
            if dec.kv_hot < dec.ctx {
                dec.tier_replaced(span.end);
            }
            dec.commit = 0;
            dec.awaiting = 0;
            dec.step_first = None;
            dec.h_src = HSrc::Plain { next: span.end };
            dec.mtp_pos = span.end;
            Ok(true)
        })
    }
}
