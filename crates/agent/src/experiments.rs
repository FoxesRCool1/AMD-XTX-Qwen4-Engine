//! All optional. Draft text stays in memory until /submit.
use super::*;
use session::State;

#[derive(Clone, Default)]
pub struct Experiments {
    pub checkpoint: bool,
    pub checkpoint_min: usize,
    pub checkpoint_replay_ms: Option<u32>,
    pub overlap: bool,
    pub draft_context: bool,
    pub draft_prefill: bool,
    pub prepared: Option<Vec<Value>>,
    pub expected: Option<(String, Vec<u32>)>,
    #[cfg(feature = "blink")]
    pub shadow: Option<std::sync::Arc<shadow::Shadow>>,
}
impl Experiments {
    pub fn shadow_enabled(&self) -> bool {
        #[cfg(feature = "blink")]
        {
            self.shadow.as_ref().is_some_and(|s| s.worker().is_ok())
        }
        #[cfg(not(feature = "blink"))]
        {
            false
        }
    }
    #[cfg(feature = "blink")]
    pub fn set_shadow(&mut self, path: &Path) {
        self.shadow = Some(std::sync::Arc::new(shadow::Shadow::new(path)));
    }
}

mod draft;
#[cfg(feature = "blink")]
mod shadow;
pub use draft::{Draft, Lines};
pub fn effort(req: &mut Value, value: Option<&str>) {
    match value {
        Some("off") => req["chat_template_kwargs"] = json!({"enable_thinking":false}),
        Some(e) => req["reasoning_effort"] = json!(e),
        None => {}
    }
}

// Read two confirmed independent paths, preserving response order. No
// speculative mutation, process execution or cross-snapshot cache lookup.
pub fn overlap(
    db: &mut Store,
    s: &State,
    calls: &[wire::Call],
    args: &[Value],
    generation: &str,
) -> Result<Vec<Value>> {
    if calls.len() != 2
        || calls.iter().any(|c| c.name != "read_range")
        || args
            .iter()
            .any(|a| !a["path"].as_str().is_some_and(|p| s.tree.contains_key(p)))
        || args[0]["path"] == args[1]["path"]
        || args
            .iter()
            .any(|a| tools::read_key(s, "read_range", a).is_some_and(|k| s.cache.contains_key(&k)))
        || !std::thread::available_parallelism().is_ok_and(|n| n.get() > 1)
    {
        return Ok(vec![]);
    }
    ensure!(!db.cancel.exists(), "cancelled");
    db.save(s,"reads_intent",json!({"generation":generation,"inputs":args.iter().map(|a|hash(a.to_string())).collect::<Vec<_>>()}),false)?;
    let obj = &db.obj;
    // A failed read is the model's to see, as on the sequential path.
    let read = |a: &Value| {
        tools::read(obj, s, "read_range", a).unwrap_or_else(|e| json!({"error":e.to_string()}))
    };
    let pair = std::thread::scope(|scope| -> Result<_> {
        let Ok(first) = std::thread::Builder::new().spawn_scoped(scope, || read(&args[0])) else {
            return Ok(vec![]);
        };
        let second = read(&args[1]);
        Ok(vec![
            first
                .join()
                .map_err(|_| anyhow::anyhow!("read worker stopped"))?,
            second,
        ])
    })?;
    if !pair.is_empty() {
        db.save(s, "reads_overlap", json!({"calls":2}), false)?;
    }
    Ok(pair)
}
