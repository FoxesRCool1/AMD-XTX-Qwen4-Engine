use super::*;
impl Gpu {
    /// Restart allocation peak tracking on an exclusive benchmark device.
    /// No allocations or counters for live buffers are changed.
    pub fn reset_allocation_peaks(&self) {
        let mut h = self.held.get();
        for held in &mut h {
            held.peak = held.bytes;
        }
        self.held.set(h);
    }

    pub(crate) fn report_heaps(&self) {
        let p = &self.mem_props;
        for (i, h) in p.memory_heaps[..p.memory_heap_count as usize]
            .iter()
            .enumerate()
        {
            eprintln!("heap {i} bytes={} {:?}", h.size, h.flags);
        }
        for (i, t) in p.memory_types[..p.memory_type_count as usize]
            .iter()
            .enumerate()
        {
            eprintln!("type {i} heap={} {:?}", t.heap_index, t.property_flags);
        }
        for h in [Heap::Device, Heap::Bar, Heap::Host] {
            eprintln!(
                "{h:?} type={:?} budget={:?}",
                self.memory_type(h),
                self.budget(h)
            );
        }
    }
}
