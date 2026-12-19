use super::*;

fn env(key: &str) -> Result<Option<String>, String> {
    std::env::var_os(key)
        .map(|s| s.into_string().map_err(|_| format!("{key}: expected MiB")))
        .transpose()
}

pub(super) fn cap(cli: Option<String>) -> Result<Option<String>, String> {
    if cli.is_some() {
        return Ok(cli);
    }
    let key = "AMD_ENGINE_VRAM_CAP_MIB";
    let value = env(key)?;
    if let Some(s) = &value
        && !matches!(s.parse::<u64>(), Ok(1..=262144))
    {
        return Err(format!("{key}: expected 1 to 262144 MiB"));
    }
    Ok(value)
}

pub(super) fn keep() -> Result<gpu::DeviceKeep, String> {
    let key = "AMD_ENGINE_DEVICE_KEEP_MIB";
    let Some(s) = env(key)? else {
        return Ok(Default::default());
    };
    s.parse()
        .ok()
        .and_then(gpu::DeviceKeep::from_mib)
        .ok_or_else(|| format!("{key}: expected 64 to 262144 MiB"))
}

/// Minimum ordinary load. A larger automatic chunk is still conditional on
/// live room after allocation. Never apply the device reserve to host staging.
pub(super) fn reserves(
    g: &Gpu,
    w: &model::Weights,
    opt: &Options,
    special: &[u32],
) -> Result<[u64; 3], Failure> {
    if super::super::uma::check(g, w, opt, special)? {
        return Ok([opt.reserve, 0, opt.reserve]);
    }
    let chunk = if gpu::window_prefill() {
        0
    } else {
        Decoder::prefill_chunk().unwrap_or(1024)
    };
    let mut cost = runtime(w, opt, special, chunk)
        .and_then(|r| r.cost())
        .map_err(Failure::Unavailable)?;
    cost.keep = opt.placement.keep;
    let shared =
        g.heap_index(Heap::Device).map_err(failure)? == g.heap_index(Heap::Bar).map_err(failure)?;
    Ok([
        cost.device_reserve(shared).map_err(Failure::Unavailable)?,
        cost.bar,
        opt.reserve,
    ])
}
