//! A second lane is optional. The model and prefill scratch are already
//! resident when P finishes. Check host headroom again before starting A/B.
use super::*;

pub(super) fn width(config: &Value, cache: &Value) -> usize {
    let available = fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("MemAvailable:"))?
                .split_whitespace()
                .nth(1)?
                .parse::<u64>()
                .ok()?
                .checked_mul(1024)
        })
        .unwrap_or_default();
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
    let available = available.min(
        config["resources"]["ram_available"]
            .as_u64()
            .unwrap_or_default(),
    );
    if backend::resources::parallel_ready(config)
        && admit(config, cache, available, cpus) == Some(true)
    {
        2
    } else {
        1
    }
}

fn admit(c: &Value, cache: &Value, available: u64, cpus: usize) -> Option<bool> {
    let window = c["seq_ctx"].as_u64()?;
    // Two full windows only. A wrapped ring can require another complete
    // set of host planes while returning a long conversation.
    if c["isolated_swarm"] != true
        || cpus < 4
        || c["seqs"] != 2
        || window == 0
        || c["kv_hot"] != window
        || cache["park_refused"] != false
    {
        return Some(false);
    }
    let resident = c["resident_host_kv_bytes"].as_u64()?;
    let active = c["checkpoint_capacity_bytes"].as_u64()?;
    let park = c["park_budget_bytes"].as_u64()?;
    if c["park"].as_u64()? == 0 || active == 0 || park == 0 {
        return Some(false);
    }
    // A replacement is copied before victims are freed. Allow up to one
    // additional shelf budget for that transition, plus the prior peak if
    // larger. Count only the increase over currently allocated host buffers.
    let peak = resident
        .checked_add(active)?
        .checked_add(park.checked_mul(2)?)?
        .max(cache["peak_bytes"].as_u64()?);
    let limit = match c.get("host_cache_budget_bytes")? {
        Value::Null => u64::MAX,
        n => n.as_u64()?,
    };
    let growth = peak.checked_sub(cache["total_bytes"].as_u64()?)?;
    Some(limit >= peak && available > growth.checked_add(8 << 30)?)
}

#[test]
fn second_lane_requires_memory_for_restore_and_real_capacity() {
    let gib = 1u64 << 30;
    let c = json!({"isolated_swarm":true,"seqs":2, "seq_ctx":65536, "kv_hot":65536, "park":3,
        "park_budget_bytes":4*gib, "host_cache_budget_bytes":null,
        "resident_host_kv_bytes":0, "checkpoint_capacity_bytes":3*gib});
    let cache = json!({"peak_bytes":2*gib,"total_bytes":gib,"park_refused":false});
    assert_eq!(admit(&c, &cache, 19 * gib, 4), Some(true));
    assert_ne!(admit(&c, &cache, 18 * gib, 4), Some(true));
    assert_ne!(admit(&c, &cache, 19 * gib, 3), Some(true));
    assert_ne!(admit(&c, &Value::Null, 19 * gib, 4), Some(true));
    for (field, n) in [
        ("seqs", 1),
        ("kv_hot", 4096),
        ("park", 0),
        ("host_cache_budget_bytes", 10 * gib),
        ("resident_host_kv_bytes", 3 * gib),
        ("park_budget_bytes", u64::MAX),
    ] {
        let mut short = c.clone();
        short[field] = json!(n);
        assert_ne!(admit(&short, &cache, 19 * gib, 4), Some(true));
    }
}
