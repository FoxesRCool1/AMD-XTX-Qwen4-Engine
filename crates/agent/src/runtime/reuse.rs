//! Reuse is scoped to one drive invocation. The task pipe has no snapshot
//! hashes, so every potentially mutating operation ends its read cache.
use super::*;
use std::collections::HashMap;
use wire::Call;

#[derive(Default)]
pub(super) struct Turn {
    reads: HashMap<String, Value>,
    timeout: Option<(String, String)>,
    check: Option<Value>,
}

impl Turn {
    pub(super) fn checked(&self) -> bool {
        self.check.is_some()
    }

    pub(super) fn lookup(&self, c: &Call, args: &Value) -> Option<Value> {
        let mut out = match c.name.as_str() {
            "run_check" => self.check.clone()?,
            "read" | "search" => self.reads.get(&key(c, args))?.clone(),
            "terminal" => {
                let (command, source) = self.timeout.as_ref()?;
                if command != &key(c, args) {
                    return None;
                }
                return Some(json!({"id":c.id,"source":source,"skipped":true,
                    "error":"Previous identical command timed out. Check partial effects and narrow the command before retrying."}));
            }
            _ => return None,
        };
        out["source"] = out.get("run").unwrap_or(&out["id"]).clone();
        if c.name != "run_check" {
            out["id"] = json!(c.id);
        }
        out["reused"] = json!(true);
        Some(out)
    }

    pub(super) fn record(&mut self, c: &Call, args: &Value, out: &Value) {
        match c.name.as_str() {
            "run_check" => self.check = Some(out.clone()),
            "apply_patch" | "write_file" if out.get("version").is_some() => self.check = None,
            "read" | "search" if out["exit"] == 0 => {
                self.reads.insert(key(c, args), out.clone());
            }
            "patch" | "terminal" => {
                self.reads.clear();
                self.timeout = (c.name == "terminal" && out["exit"] == 124)
                    .then(|| (key(c, args), c.id.clone()));
            }
            _ => {}
        }
    }
}

fn key(c: &Call, args: &Value) -> String {
    hash(json!([c.name, args]).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, id: &str) -> Call {
        Call {
            name: name.into(),
            id: id.into(),
            ..Default::default()
        }
    }

    #[test]
    fn checks_expire_on_edit_and_never_cross_turns() {
        let mut turn = Turn::default();
        let check = call("run_check", "one");
        let patch = call("apply_patch", "two");
        let args = json!({});
        turn.record(&check, &args, &json!({"run":"one","error":"check timeout"}));
        assert!(turn.checked());
        assert_eq!(turn.lookup(&check, &args).unwrap()["source"], "one");
        assert!(!Turn::default().checked());
        turn.record(&patch, &args, &json!({"error":"bad version"}));
        assert!(turn.checked());
        turn.record(&patch, &args, &json!({"version":"new"}));
        assert!(!turn.checked());
        assert!(turn.lookup(&check, &args).is_none());
    }

    #[test]
    fn failures_are_not_cached_as_reads_and_effects_are_never_replayed() {
        let mut turn = Turn::default();
        let read = call("read", "a");
        let edit = call("patch", "b");
        let args = json!({"path":"foo"});
        turn.record(&read, &args, &json!({"exit":1}));
        assert!(turn.lookup(&read, &args).is_none());
        turn.record(&read, &args, &json!({"exit":0,"id":"a","output":"ok"}));
        assert_eq!(turn.lookup(&call("read", "c"), &args).unwrap()["id"], "c");
        assert!(turn.lookup(&read, &json!({"path":"bar"})).is_none());
        turn.record(&edit, &json!({}), &json!({"exit":1}));
        assert!(turn.lookup(&read, &args).is_none());
        assert!(turn.lookup(&edit, &json!({})).is_none());
    }
}
