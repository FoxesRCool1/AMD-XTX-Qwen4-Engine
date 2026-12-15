use super::*;

const TARGETS: [(&str, &str, u64, &str); 6] = [
    ("instant", "low", 32, "off"),
    ("daily", "auto", 64, "auto"),
    ("coding", "high", 128, "auto"),
    ("research", "high", 256, "on"),
    ("quality", "high", 128, "on"),
    ("gaming", "low", 16, "off"),
];
pub fn targets() -> Value {
    json!({"profiles":TARGETS,"columns":["name","effort","context_ki","swarm"],"use":"/profile NAME [field=value ...] to preview","auto":"explicit delegation only","gaming":"a prompt cap does not release VRAM"})
}
pub fn fields(name: &str, capacity: u64) -> Result<String> {
    let (key, edits) = name.split_once(' ').unwrap_or((name, ""));
    let (_, effort, window, swarm) = TARGETS
        .iter()
        .find(|r| r.0 == key)
        .context("unknown profile")?;
    let limit = [256u64, 128, 64, 32, 16]
        .into_iter()
        .find(|n| n * 1024 <= capacity && n <= window)
        .context("worker limit below 16k")?;
    let mode = if *swarm == "on" { "on" } else { "off" };
    Ok(format!(
        "plan effort={effort} context={limit}k swarm={mode} {edits}"
    ))
}
