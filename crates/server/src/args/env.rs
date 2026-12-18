//! Environment overrides checked at start.

/// Check the prefill and cache overrides before decoder construction to report errors at
/// start and not a panic at the first request.
pub fn check_prefill_chunk() -> Result<(), String> {
    let most = engine::decode::BATCH_MAX;
    if let Ok(v) = std::env::var("PF_BATCH_TOK")
        && !v.parse::<u32>().is_ok_and(|n| n <= most)
    {
        return Err(format!("PF_BATCH_TOK = {v}: 0 (off) to {most}"));
    }
    if let Ok(v) = std::env::var("KV_HOT")
        && !matches!(v.parse::<u32>(),Ok(n) if (engine::attn::HOT_MIN..=262144).contains(&n) && n.is_multiple_of(1024))
    {
        return Err(format!(
            "KV_HOT = {v}: expected a multiple of 1024 from 4096 to 262144"
        ));
    }
    if let Ok(v) = std::env::var("KV_SLOTS")
        && !matches!(v.parse::<u32>(),Ok(n) if n==0 || (n.is_power_of_two() && (engine::attn::SLOTS_MIN..=131072).contains(&n)))
    {
        return Err(format!(
            "KV_SLOTS = {v}: zero or a power of two from 2048 to 131072"
        ));
    }
    let Ok(v) = std::env::var("PF_MAX_TOK") else {
        return Ok(());
    };
    let max = engine::decode::PF_MAX;
    match v.parse::<u32>() {
        Ok(n) if n.is_multiple_of(64) && (64..=max).contains(&n) => Ok(()),
        _ => Err(format!(
            "PF_MAX_TOK = {v}: a multiple of 64 from 64 to {max}"
        )),
    }
}
