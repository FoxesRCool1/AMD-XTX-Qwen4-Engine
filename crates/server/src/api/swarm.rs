//! Optional advice on a dedicated local test server. No interaction with admission,
//! tokenization, the sampling policy or the identity of a reusable prefix.
use super::*;
use engine::spec::swarm::{Decision, Hint, Reference};

fn branch(v: &Value) -> Option<u8> {
    let [id] = v.as_str()?.as_bytes() else {
        return None;
    };
    id.is_ascii_uppercase().then_some(*id)
}

pub(super) fn pair(v: &Value) -> Option<crate::worker::SwarmPair> {
    let group: [u8; 64] = v["group"].as_str()?.as_bytes().try_into().ok()?;
    let role = branch(&v["role"])?;
    (group.iter().all(u8::is_ascii_hexdigit) && matches!(role, b'A' | b'B'))
        .then_some(crate::worker::SwarmPair { group, role })
}

fn reference(v: &Value) -> Option<Reference> {
    Some(Reference {
        branch: branch(&v["branch"])?,
        generation: v["generation"].as_u64()?,
    })
}

fn parse_hint(v: &Value, shadow: bool, n: usize) -> Option<Hint> {
    let workflow = v["workflow"].as_u64()?;
    let branch = branch(&v["branch"])?;
    let parent = match v.get("parent") {
        Some(p) => Some(reference(p)?),
        None => None,
    };
    let finished = match v.get("finished") {
        Some(a) => {
            let a = a.as_array()?;
            if a.len() > 8 {
                return None;
            }
            a.iter().map(reference).collect::<Option<Vec<_>>>()?
        }
        None => vec![],
    };
    let fork_at = v["fork_at"]
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .filter(|&p| p > 0 && p < n);
    Some(Hint {
        shadow,
        workflow,
        branch,
        previous: v["previous"].as_u64(),
        parent,
        finished,
        fork_at,
        soon: v["soon"].as_bool().unwrap_or(false),
    })
}

pub(super) fn advice(
    app: &App,
    req: &Value,
    n: usize,
    cached: bool,
) -> Result<Option<Hint>, ApiError> {
    let Some(mode) = app.config.get("swarm").and_then(Value::as_str) else {
        return Ok(None);
    };
    let Some(v) = req.get("swarm").filter(|_| cached) else {
        return Ok(None);
    };
    parse_hint(v, mode == "shadow", n)
        .map(Some)
        .ok_or_else(|| ApiError::bad("invalid swarm hint"))
}

pub(super) fn report(d: &Decision) -> Value {
    json!({
        "generation":d.generation, "shadow":d.shadow,
        "original_seq":d.original,"proposed_seq":d.proposed,
        "skip":d.skip,"fallback":d.fallback,"retain":d.retain,
        "fork_at":d.fork_at,"checkpoint":d.checkpoint,
        "checkpoint_bytes":d.checkpoint_bytes, "copy_bytes":d.copy_bytes,
        "copy_wall_ms":d.copy_s*1e3, "copy_gpu_ms":d.copy_gpu_us/1e3, "replay_ms":d.replay_us as f64/1e3,
        "victim_ms":d.victim_us as f64/1e3,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_complementary_lanes_with_the_same_tag_match() {
        let tag = |role: &str, group: &str| pair(&json!({"role": role, "group": group}));
        let group = "a".repeat(64);
        let a = tag("A", &group).unwrap();
        let b = tag("B", &group).unwrap();
        assert!(a.siblings(b) && b.siblings(a));
        assert!(!a.siblings(a));
        assert!(!a.siblings(tag("B", &"b".repeat(64)).unwrap()));
        assert!(tag("P", &group).is_none());
        assert!(tag("A", "short").is_none());
        assert!(tag("B", &"z".repeat(64)).is_none());
        assert!(pair(&Value::Null).is_none());
    }

    #[test]
    fn bounded_hints() {
        let mut v =
            json!({"workflow":1,"branch":"B","fork_at":512,"parent":{"branch":"P","generation":1}});
        assert_eq!(parse_hint(&v, true, 513).unwrap().fork_at, Some(512));
        assert_eq!(parse_hint(&v, false, 512).unwrap().fork_at, None);
        v["finished"] = json!(vec![v["parent"].clone(); 9]);
        assert!(parse_hint(&v, false, 1000).is_none());
        assert!(parse_hint(&json!({"workflow":1,"branch":"invalid"}), true, 1).is_none());
    }
}
