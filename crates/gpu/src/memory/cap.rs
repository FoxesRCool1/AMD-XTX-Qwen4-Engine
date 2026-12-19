//! Test-only physical heap ceiling. Keep the unmodified snapshot for diagnostics.
use super::*;

impl HeapBudget {
    pub fn capped(self, cap: Option<u64>) -> Self {
        let removed = self.size.saturating_sub(cap.unwrap_or(self.size));
        Self {
            budget: self.budget.saturating_sub(removed),
            ..self
        }
    }
}

#[derive(Default)]
pub(crate) struct Admission {
    cap: Option<u64>,
    planned: bool,
    radv: bool,
    pub(super) keep: DeviceKeep,
}

impl Admission {
    pub(crate) fn new(driver: vk::DriverId) -> Self {
        Self {
            radv: driver == vk::DriverId::MESA_RADV,
            ..Self::default()
        }
    }

    /// RADV charges the process's own BAR buffers to the invisible heap too.
    /// A 333 MiB BAR buffer cost 317 MiB of device budget on the split XTX.
    /// Correct only a verified split heap with a separate kernel free-space
    /// bound. Never credit more than the live buffers or driver usage.
    pub(super) fn split_budget(
        &self,
        device: HeapBudget,
        bar: HeapBudget,
        held: u64,
        kernel_free: Option<u64>,
    ) -> u64 {
        if device.budget == 0 {
            return 0;
        }
        let others = bar.size.saturating_sub(bar.budget);
        let mut budget = device.budget.saturating_add(others);
        if let Some(free) = kernel_free {
            if self.planned && self.radv {
                budget = budget.saturating_add(held.min(bar.usage));
            }
            budget = budget.min(device.usage.saturating_add(free));
        }
        budget.min(device.size)
    }

    fn reserve(&self, local: bool) -> Option<u64> {
        if local {
            Some(self.keep.bytes())
        } else if self.planned || self.cap.is_some() {
            Some(0)
        } else {
            None
        }
    }
}

impl Gpu {
    /// Opt in to checking the separate BAR and host heaps on planned loads.
    pub fn enable_placement_checks(&mut self, cap: Option<u64>) {
        self.admission.cap = cap;
        self.admission.planned = true;
    }

    /// Set once before the load, never on a per-request or per-token path.
    pub fn set_vram_cap(&mut self, bytes: Option<u64>) {
        self.admission.cap = bytes;
    }

    pub fn budget(&self, heap: Heap) -> Result<HeapBudget> {
        let raw = self.raw_budget(heap)?;
        if let Some(cap) = self.admission.cap {
            let index = self.heap_index(heap)?;
            if heap != Heap::Host
                || index == self.heap_index(Heap::Device)?
                || index == self.heap_index(Heap::Bar)?
            {
                return Ok(raw.capped(Some(cap)));
            }
        }
        Ok(raw)
    }

    pub(super) fn admit_buffer(&self, heap: Heap, bytes: u64) -> Result<()> {
        #[cfg(feature = "kv-sweep")]
        self.sweep_budget(if heap == Heap::Host { 0 } else { bytes }, false)?;
        let local = heap == Heap::Device
            || (heap == Heap::Bar && self.heap_index(heap)? == self.heap_index(Heap::Device)?);
        if let Some(reserve) = self.admission.reserve(local) {
            self.check_budget(heap, bytes, reserve)?;
        }
        Ok(())
    }
}

#[test]
fn cap_never_adds_budget() {
    let b = HeapBudget {
        size: 24,
        budget: 21,
        usage: 4,
    };
    for cap in [None, Some(24), Some(25), Some(u64::MAX)] {
        assert_eq!(b.capped(cap).free(), 17);
    }
    assert_eq!(b.capped(Some(20)).free(), 13);
    assert_eq!(b.capped(Some(2)).free(), 0);
    assert_eq!(HeapBudget { budget: 1, ..b }.capped(Some(24)).free(), 0);
}

#[test]
fn separate_heap_checks_require_opt_in() {
    let mut policy = Admission::default();
    assert_eq!(policy.reserve(true), Some(DEVICE_KEEP));
    assert_eq!(policy.reserve(false), None);
    policy.planned = true;
    assert_eq!(policy.reserve(false), Some(0));
    policy.planned = false;
    policy.cap = Some(1 << 20);
    assert_eq!(policy.reserve(false), Some(0));
    assert_eq!(policy.reserve(true), Some(DEVICE_KEEP));
}

#[test]
fn own_bar_credit_is_bounded_by_kernel_and_reserved_for_planned_radv() {
    let device = HeapBudget {
        size: 23552,
        budget: 21000,
        usage: 20000,
    };
    let bar = HeapBudget {
        size: 1024,
        budget: 924,
        usage: 333,
    };
    let mut policy = Admission::new(vk::DriverId::MESA_RADV);
    assert_eq!(policy.split_budget(device, bar, 333, Some(1500)), 21100);
    policy.planned = true;
    assert_eq!(policy.split_budget(device, bar, 333, None), 21100);
    assert_eq!(policy.split_budget(device, bar, 333, Some(1417)), 21417);
    assert_eq!(policy.split_budget(device, bar, 400, Some(1500)), 21433);
    assert_eq!(policy.split_budget(device, bar, 123, Some(1500)), 21223);
    let missing = HeapBudget {
        budget: 0,
        ..device
    };
    assert_eq!(policy.split_budget(missing, bar, 333, Some(1500)), 0);
    policy.radv = false;
    assert_eq!(policy.split_budget(device, bar, 333, Some(1500)), 21100);
}
