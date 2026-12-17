//! Refusals are model feedback, never tool executions or replayable effects.
use super::*;
use std::collections::{HashMap, HashSet};
use wire::Call;

#[derive(Default)]
pub(super) struct Recovery {
    pub failed: u64,
    pub patches: u64,
    pub commands: u64,
    invalid: usize,
    errors: HashSet<String>,
    last: HashMap<String, String>,
    refused: HashSet<String>,
}

fn key(s: &State, c: &Call, a: &Value) -> String {
    let mut args = a.clone();
    args.sort_all_objects();
    hash(json!([c.name, args, fingerprint(&s.tree)]).to_string())
}

impl Recovery {
    pub fn refused(&self, s: &State, c: &Call, a: &Value) -> bool {
        !self.refused.is_empty() && self.refused.contains(&key(s, c, a))
    }

    pub fn invalid(
        &mut self,
        s: &State,
        policy: &Policy,
        calls: &[Call],
        mut batch: Vec<Value>,
    ) -> Option<Vec<Value>> {
        self.invalid += 1;
        if self.invalid > 2 {
            return None;
        }
        for (i, c) in calls.iter().enumerate() {
            let error = match policy.validate(s, c) {
                Ok(_) => "Skipped because another call in this group was invalid.".to_string(),
                Err(e) => e.to_string(),
            };
            let call = &mut batch[0]["tool_calls"][i];
            // Keep the next rendered history valid even for broken JSON.
            if !wire::parse(c.arguments.as_bytes()).is_ok_and(|v| v.is_object()) {
                call["function"]["arguments"] = json!("{}");
            }
            let result = json!({"role":"tool","tool_call_id":call["id"],"name":c.name,
                "content":json!({"error":error,"executed":false}).to_string()});
            batch.push(result);
        }
        Some(batch)
    }

    pub fn observe(
        &mut self,
        s: &State,
        c: &Call,
        a: &Value,
        out: &mut Value,
        cached: bool,
    ) -> Result<()> {
        let failed = out.get("error").is_some() || out["passed"] == false;
        if !s.close_turns {
            if !cached && failed {
                ensure!(
                    self.errors.insert(
                        json!([
                            c.name,
                            a,
                            fingerprint(&s.tree),
                            out["error"],
                            out["artifact"]
                        ])
                        .to_string()
                    ),
                    "repeated failure without new evidence"
                );
            }
            return Ok(());
        }
        if !failed && !out["exit"].as_i64().is_some_and(|code| code != 0) {
            // The pipe cannot fingerprint its tree. A successful command or
            // patch can change it, just as a local edit changes a snapshot.
            if matches!(c.name.as_str(), "patch" | "terminal") {
                self.patches += u64::from(c.name == "patch");
                self.commands += u64::from(c.name == "terminal");
                self.last.clear();
                self.refused.clear();
            }
            return Ok(());
        }
        if !cached {
            self.failed += 1;
        }
        let call = key(s, c, a);
        let evidence =
            hash(json!([out["error"], out["artifact"], out["exit"], out["output"]]).to_string());
        if self.last.insert(call.clone(), evidence.clone()).as_ref() == Some(&evidence) {
            self.refused.insert(call);
            out["notice"] = json!(
                "Repeated failure without new evidence. This call will be refused. Change the arguments or inspect another source."
            );
        }
        Ok(())
    }
}
