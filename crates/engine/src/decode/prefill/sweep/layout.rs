//! Byte ranges in the single device-addressed owner. No descriptors are bound.
use super::*;

pub(super) const PAGE_BYTES: u64 = PAGE as u64 * CELL;
#[cfg(any(test, feature = "kv-sweep"))]
pub(super) const DEFAULT: u32 = 280;

#[cfg(any(test, feature = "kv-sweep"))]
pub(super) fn options(
    mode: Option<&str>,
    pages: Option<&str>,
) -> Result<Option<(bool, u32, bool)>> {
    match (mode, pages) {
        (None, _) => Ok(None),
        (Some("plain"), None) => Ok(Some((false, DEFAULT, false))),
        (Some("pinned"), None | Some("280")) => Ok(Some((true, DEFAULT, false))),
        (Some("pinned"), Some("440")) => Ok(Some((true, 440, false))),
        (Some("bounded"), Some("256")) => Ok(Some((true, 256, true))),
        (Some("bounded"), Some("280")) => Ok(Some((true, 280, true))),
        (Some("bounded"), _) => Err(gpu::Error::Missing(
            "PF_KV_SWEEP=bounded requires PF_KV_SWEEP_PAGES=256 or 280".into(),
        )),
        (_, None) => Ok(None),
        _ => Err(gpu::Error::Missing(
            "PF_KV_SWEEP_PAGES requires PF_KV_SWEEP=pinned and 280 or 440".into(),
        )),
    }
}

#[cfg(feature = "kv-sweep")]
pub(super) fn configured() -> Result<Option<(bool, u32, bool)>> {
    let get = |key: &str| std::env::var_os(key).map(|s| s.to_string_lossy().into_owned());
    options(
        get("PF_KV_SWEEP").as_deref(),
        get("PF_KV_SWEEP_PAGES").as_deref(),
    )
}

#[derive(Clone, Copy, Debug)]
pub(in crate::decode::prefill) struct Layout {
    pub(in crate::decode::prefill) pages: u32,
    pub(in crate::decode::prefill) plane: u64,
    pub(super) rings: u64,
    pub(super) index: u64,
    pub(super) bytes: u64,
    pub(in crate::decode::prefill) bounded: bool,
}

impl Layout {
    pub(in crate::decode::prefill) fn new(ctx: u32, hot: u32, pages: u32) -> Result<Self> {
        Self::for_mode(ctx, hot, pages, false)
    }

    pub(in crate::decode::prefill) fn for_mode(
        ctx: u32,
        hot: u32,
        pages: u32,
        bounded: bool,
    ) -> Result<Self> {
        if pages == 0
            || !matches!(ctx, 524288 | 786432 | 1048576)
            || (!bounded && ctx != 524288)
            || hot == 0
            || hot >= ctx
        {
            return Err(gpu::Error::Missing(
                "invalid sweep context or page count".into(),
            ));
        }
        let ring = AttnCache::host_bytes(hot, true);
        let rings = ring * u64::from(LAYERS);
        let index = AttnCache::bytes_hot(ctx, true, 0);
        let bytes = rings + u64::from(LAYERS) * index;
        let plane = u64::from(pages) * PAGE_BYTES;
        let layout = Self {
            pages,
            plane,
            rings,
            index,
            bytes,
            bounded,
        };
        layout.validate(0, plane, rings, bytes)?;
        if bytes > gpu::ARENA_MAX
            || (!layout.bounded && ctx.div_ceil(PAGE) > pages)
            || ring < index
            || !ring.is_multiple_of(gpu::ALIGN)
            || !index.is_multiple_of(gpu::ALIGN)
        {
            return Err(gpu::Error::Missing(
                "invalid sweep arena, ring, or indexer range".into(),
            ));
        }
        Ok(layout)
    }

    pub(super) fn validate(&self, base: u64, v: u64, indexer: u64, size: u64) -> Result<()> {
        let end = v.checked_add(self.plane);
        let usable = indexer.min(size).min(self.rings);
        // page size and both decode strides are multiples of the BDA alignment.
        if self.plane > v
            || v != self.plane
            || !v.is_multiple_of(gpu::ALIGN)
            || !base.is_multiple_of(gpu::ALIGN)
            || base.checked_add(self.bytes).is_none()
            || end.is_none_or(|e| e > usable)
            || self.bytes > size
            || self.plane / CELL > u64::from(u32::MAX)
        {
            return Err(gpu::Error::Missing(format!(
                "sweep requested={} possible={} missing_bytes={} K=0 V={v} indexer={indexer} owner={size} alignment={}",
                self.pages,
                usable / (2 * PAGE_BYTES),
                (2 * self.plane).saturating_sub(usable),
                gpu::ALIGN
            )));
        }
        Ok(())
    }

    pub(super) fn moves(self) -> impl Iterator<Item = (u64, u64)> {
        let ring = self.rings / u64::from(LAYERS);
        (0..u64::from(LAYERS - 1)).map(move |i| {
            let src = self.rings + i * self.index;
            let dst = i * (ring + self.index) + ring;
            // Each destination ends before this and all later sources.
            assert!(dst + self.index <= src && src + self.index <= self.bytes);
            (src, dst)
        })
    }
}
