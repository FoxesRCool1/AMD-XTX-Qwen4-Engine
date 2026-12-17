use super::*;
impl Gpu {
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
