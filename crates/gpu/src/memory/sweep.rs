//! Extra board-wide headroom for the opt-in page comparison. BAR allocations
//! consume physical VRAM even when exposed through another Vulkan heap.
use super::*;

const MIB: u64 = 1 << 20;
fn reserve(total: u64) -> u64 {
    total
        .div_ceil(8)
        .next_multiple_of(256 * MIB)
        .max(1024 * MIB)
}

impl Gpu {
    /// Check only future growth. Both the DRM and Vulkan counters include
    /// already resident allocations, so live process bytes are never subtracted.
    pub fn sweep_budget(&self, growth: u64, report: bool) -> Result<()> {
        if std::env::var_os("PF_KV_BUDGET").is_none()
            && !(std::env::var_os("PF_KV_SWEEP_PAGES").is_some()
                && std::env::var_os("PF_KV_SWEEP").is_some())
        {
            return Ok(());
        }
        let read = |key| {
            self.sysfs
                .as_ref()
                .and_then(|p| sysfs_bytes(&p.join(key)))
                .ok_or_else(|| Error::Missing(format!("missing GPU counter {key}")))
        };
        let total = read("mem_info_vram_total")?;
        let used = read("mem_info_vram_used")?;
        let keep = reserve(total);
        let free = total
            .saturating_sub(used)
            .min(self.budget(Heap::Device)?.free());
        let need = growth.saturating_add(keep).saturating_add(64 * MIB);
        if report {
            eprintln!(
                "sweep budget total={total} used={used} free={free} reserve={keep} uncertainty={} growth={growth} short={}",
                64 * MIB,
                need.saturating_sub(free)
            );
        }
        if need > free {
            return Err(Error::OutOfBudget {
                heap: Heap::Device,
                need,
                free,
            });
        }
        Ok(())
    }
}

#[test]
fn desktop_reserve_rounds_up() {
    for (mib, expected) in [
        (4096, 1024),
        (8192, 1024),
        (8193, 1280),
        (12288, 1536),
        (24560, 3072),
        (24577, 3328),
    ] {
        assert_eq!(reserve(mib * MIB), expected * MIB);
    }
    assert_eq!(reserve(8192 * MIB + 1), 1280 * MIB);
}
