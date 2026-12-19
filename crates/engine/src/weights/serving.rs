use super::*;

/// Omit the embedded draft block entirely when the server runs plain decoding.
pub fn load_serving(
    gpu: &Gpu,
    model: &Model,
    reserve: u64,
    layers: usize,
    mtp: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<(DeviceWeights, LoadReport)> {
    load_reserved(gpu, model, [reserve, 0, reserve], layers, mtp, cancelled)
}

/// As load_serving, with independent decoder headroom for device, BAR and host.
/// Shared BAR headroom is already included in the device reserve.
pub fn load_reserved(
    gpu: &Gpu,
    model: &Model,
    [device_keep, bar_keep, host_keep]: [u64; 3],
    layers: usize,
    mtp: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<(DeviceWeights, LoadReport)> {
    let mut p = serving_plan(model, true, layers, mtp);
    if gpu
        .check_budget(Heap::Bar, p.bytes(Heap::Bar), BAR_KEEP.max(bar_keep))
        .is_err()
    {
        p = serving_plan(model, false, layers, mtp);
    }
    // With full ReBAR the embedding and device weights can share a physical heap.
    let mut need = p.bytes(Heap::Device);
    let device = gpu.heap_index(Heap::Device)?;
    if gpu.heap_index(Heap::Bar)? == device {
        need += p.bytes(Heap::Bar);
    } else if bar_keep > 0 {
        gpu.check_budget(Heap::Bar, p.bytes(Heap::Bar), bar_keep)?;
    }
    gpu.check_budget(Heap::Device, need, device_keep)?;
    if layers > 0 {
        let host = gpu.heap_index(Heap::Host)?;
        if host == device || host == gpu.heap_index(Heap::Bar)? {
            return Err(gpu::Error::Missing(
                "host experts need a separate system memory heap".into(),
            ));
        }
        // Double-buffered staging plus headroom for other host allocations.
        gpu.check_budget(
            Heap::Host,
            p.bytes(Heap::Host),
            (2 * STAGING).saturating_add(host_keep),
        )?;
    }
    upload_plan(gpu, model, p, cancelled)
}
