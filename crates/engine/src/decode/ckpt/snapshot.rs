//! A fixed layout for one settled text checkpoint. Neither addresses nor buffer
//! lengths come from disk. Copy only complete pooled keys. The raw ring in
//! ckpt_parts rebuilds the open block when it closes.
use super::*;

impl Decoder<'_> {
    /// Size of a text snapshot on this decoder, including the MTP cache.
    /// No vision positions, multiple seats, or uninitialized raw ring entries.
    pub fn snapshot_bytes(&self, len: u32) -> Option<u64> {
        if self.vision() || self.seq_count() != 1 || !(8..self.ctx).contains(&len) {
            return None;
        }
        let cells = u64::from(len) * AttnCache::cell_bytes(self.kv_q8);
        let pooled = u64::from(len / 4) * 256;
        Some(self.checkpoint_bytes() + (2 * cells + pooled) * self.caches.len() as u64)
    }

    /// The same sequence of ranges in both directions. Tiered K/V always
    /// crosses the snapshot boundary in logical order through the host planes.
    fn snapshot_planes(&self, len: u32) -> Vec<(&Buffer, u64, u64)> {
        let c = self.cache_layout();
        let cells = u64::from(len) * AttnCache::cell_bytes(self.kv_q8);
        let mut parts = Vec::with_capacity(3 * self.caches.len());
        for (i, cache) in self.caches.iter().enumerate() {
            let (kv, k, v) = if c.tiered() {
                (&self.hosts[i], c.hk(), c.hv())
            } else {
                (cache, c.k(), c.v())
            };
            parts.extend([
                (kv, k, cells),
                (kv, v, cells),
                (cache, c.pooled(), u64::from(len / 4) * 256),
            ]);
        }
        parts
    }

    /// Only a host allocation refusal is a safe miss. Copy errors must reach
    /// the worker's stop path, even when the file is optional.
    fn stage_snapshot(
        &mut self,
        len: u32,
        f: impl FnOnce(&mut Self, &mut Buffer) -> Result<bool>,
    ) -> Result<bool> {
        let Some(n) = self.snapshot_bytes(len) else {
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
        len: u32,
        write: impl FnOnce(&[u8]) -> bool,
    ) -> Result<bool> {
        let Some(i) = self
            .slots
            .iter()
            .position(|s| s.len == len && s.h_src == HSrc::Plain { next: len } && s.mtp_pos == len)
        else {
            return Ok(false);
        };
        self.stage_snapshot(len, |dec, buf| {
            if dec.kv_hot < dec.ctx {
                dec.tier_sync(len)?;
            }
            let state = &dec.slots[i].buf;
            dec.gpu.once(|r| {
                r.copy(state, 0, buf, 0, state.size);
                let mut at = state.size;
                for (src, offset, n) in dec.snapshot_planes(len) {
                    r.copy(src, offset, buf, at, n);
                    at += n;
                }
                assert_eq!(at, buf.size);
            })?;
            // SAFETY: once waited for completion and this staging buffer is private.
            Ok(write(unsafe { buf.bytes_mut() }))
        })
    }

    pub(crate) fn import_snapshot(
        &mut self,
        len: u32,
        read: impl FnOnce(&mut [u8]) -> bool,
    ) -> Result<bool> {
        self.stage_snapshot(len, |dec, buf| {
            // SAFETY: no submission has used this private host allocation.
            if !read(unsafe { buf.bytes_mut() }) {
                return Ok(false);
            }
            dec.gpu.once(|r| {
                let mut at = 0;
                for (dst, offset, n) in dec.ckpt_parts().into_iter().chain(dec.snapshot_planes(len))
                {
                    r.copy(buf, at, dst, offset, n);
                    at += n;
                }
                assert_eq!(at, buf.size);
            })?;
            if dec.kv_hot < dec.ctx {
                dec.tier_replaced(len);
            }
            dec.commit = 0;
            dec.awaiting = 0;
            dec.step_first = None;
            dec.h_src = HSrc::Plain { next: len };
            dec.mtp_pos = len;
            Ok(true)
        })
    }
}
