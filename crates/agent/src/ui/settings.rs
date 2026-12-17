//! Read-only capability projection. Control plans are still built by the host.
use super::*;

const TABS: [&str; 5] = ["General", "Performance", "Agents", "Context", "Tools"];
type Rows = Vec<(String, String)>;

fn entry(label: impl Into<String>, action: impl Into<String>) -> (String, String) {
    (label.into(), action.into())
}
fn disabled(label: &str, why: &str) -> (String, String) {
    entry(format!("{label}  [{why}]"), "")
}
pub(super) fn display(value: &Value) -> String {
    match value {
        Value::String(s) => clean(s),
        Value::Number(n) => n.to_string(),
        Value::Bool(true) => "on".into(),
        Value::Bool(false) => "off".into(),
        _ => "-".into(),
    }
}
impl Ui {
    pub(super) fn engine(&mut self) {
        self.switch_tab(0);
    }
    pub(super) fn switch_tab(&mut self, index: usize) {
        let Some(now) = &self.values else { return };
        let tab = index % TABS.len();
        let c = &self.config;
        let capacity = c["seq_ctx"].as_u64().unwrap_or_default();
        let cap = now.settings.window.unwrap_or(capacity);
        let can_swarm = self.edits && self.checks && self.role_budget;
        let toggle = if now.settings.swarm {
            entry(
                "Switch swarm off · Space to preview",
                "/engine plan swarm=off",
            )
        } else if can_swarm {
            entry(
                "Switch swarm on · Space to preview",
                "/engine plan swarm=on",
            )
        } else {
            disabled("Swarm off", "needs edit, check and role budget")
        };
        let mut rows: Rows = vec![];
        let mut selected = 0;
        match tab {
            0 => {
                for (i, e) in control::LEVELS.iter().enumerate() {
                    let active = now.effort == *e;
                    if active {
                        selected = i;
                    }
                    rows.push(entry(
                        format!("Effort {e}  {}", if active { "[selected]" } else { "" }),
                        format!("/effort {e}"),
                    ));
                }
                for size in crate::budget::WINDOWS_KI {
                    if size * 1024 <= capacity {
                        let current = if size * 1024 == cap {
                            "selected"
                        } else {
                            "preview"
                        };
                        rows.push(entry(
                            format!("Session context {size}k · {current}"),
                            format!("/engine plan context={size}k"),
                        ));
                    }
                }
                let values = serde_json::to_value(now).unwrap();
                for (field, range) in [
                    ("temperature", "0..2"),
                    ("thinking", "below output"),
                    ("output", "within cap"),
                ] {
                    let v = &values[field];
                    let current = if v.is_null() {
                        "auto".into()
                    } else {
                        display(v)
                    };
                    rows.push(entry(
                        format!("Set {field} · {current} · {range}"),
                        format!("/engine {field}="),
                    ));
                }
                rows.push(entry("Profiles · preview target", "/profile"));
                rows.push(entry(
                    format!("Model · {} · local candidates", display(&c["model_id"])),
                    "/model",
                ));
                rows.push(entry(
                    "Capabilities and startup options",
                    "/engine capabilities",
                ));
                rows.push(entry("Refresh worker state", "/engine refresh"));
                rows.push(if self.can_undo_settings {
                    entry("Undo previous settings", "/engine undo")
                } else {
                    disabled("Undo previous settings", "no prior change")
                });
            }
            1 => {
                rows.push(entry("Last completion · F7 telemetry", "/status"));
                for (label, key) in [
                    ("Model profile", "profile"),
                    ("MTP", "mtp_active"),
                    ("Draft depth", "spec_depth"),
                    ("KV format", "kv"),
                    ("Hot KV tokens", "kv_hot"),
                    ("Prefill chunk", "prefill_chunk_tokens"),
                    ("Host KV bytes", "resident_host_kv_bytes"),
                    ("Host cache budget bytes", "host_cache_budget_bytes"),
                    ("Native checkpoint", "native_checkpoint"),
                    ("Checkpoint bytes", "checkpoint_capacity_bytes"),
                    ("Idle unload seconds", "idle_unload_s"),
                ] {
                    rows.push(disabled(
                        &format!("{label} · {}", display(&c[key])),
                        if c[key].is_null() {
                            "unreported"
                        } else {
                            "worker startup"
                        },
                    ));
                }
                rows.push(disabled("Prefix cache", "managed by worker"));
                rows.push(disabled("Instant Context", "native startup only"));
                rows.push(disabled("VRAM budget", "no session control"));
                if self.native {
                    rows.push(entry("Sleep private worker · save snapshot", "/sleep"));
                    rows.push(entry("Wake private worker", "/wake"));
                } else {
                    rows.push(disabled("Sleep and wake", "private native worker only"));
                }
            }
            2 => {
                rows.push(entry("Swarm dashboard · F4", "/swarm"));
                rows.push(toggle);
                rows.push(disabled(
                    &format!("Slots · {}", display(&c["seqs"])),
                    "worker startup",
                ));
                rows.push(disabled(
                    "P contract, A fix, B tests, C review",
                    "Harness roles",
                ));
                rows.push(disabled(
                    "Reviewer and quality gates",
                    "required by workflow",
                ));
                rows.push(disabled("Worker limit", "scheduler owned"));
                rows.push(disabled("Auto delegation", "no routing contract"));
                rows.push(disabled(
                    &format!("Decision model · {}", display(&c["decision_mode"])),
                    "worker startup",
                ));
                if can_swarm {
                    rows.push(entry("One reviewed fix", "/swarm "));
                    rows.push(entry("Request paired lanes if supported", "/swarm2 "));
                }
                rows.push(entry("Inspect candidate changes", "/diff"));
            }
            3 => {
                rows.push(entry("Context dashboard · F3", "/context"));
                rows.push(disabled(
                    &format!(
                        "Last reserve · {} tokens",
                        display(&self.context["reserve"])
                    ),
                    "Harness admission",
                ));
                rows.push(entry(
                    format!("Set output · {} requested", now.output),
                    "/engine output=",
                ));
                rows.push(entry(
                    "Restore worker context cap · preview",
                    "/engine plan context=auto",
                ));
                rows.push(entry("Compact with the Harness", "/compact"));
                rows.push(entry("Protect instruction", "/pin "));
                rows.push(entry("Unprotect instruction", "/unpin "));
                rows.push(entry("Bookmark current revision", "/snapshot"));
                rows.push(entry("Restore revision on this branch", "/restore "));
                rows.push(entry("Recall archived history", "/recall"));
                rows.push(entry("Manage attachments", "/attachments"));
                rows.push(entry("Manage tool results", "/context results"));
                rows.push(disabled("Automatic compaction", "Harness policy"));
            }
            _ => {
                rows.push(entry("Skills and extensions · F6", "/skills"));
                rows.push(entry("MCP servers and schemas", "/mcp"));
                rows.push(entry("Inspect tool permissions", "/permissions"));
                rows.push(entry("Recent tool output · Ctrl+O", "/tools"));
                rows.push(entry("Attach from project snapshot", "/attach @"));
                rows.push(disabled(
                    if self.edits {
                        "Filesystem · isolated edit"
                    } else {
                        "Filesystem · read only"
                    },
                    "launch policy",
                ));
                rows.push(disabled(
                    if self.trust {
                        "Project extensions · trusted"
                    } else {
                        "Project extensions · off"
                    },
                    "launch policy",
                ));
                rows.push(disabled("Network · MCP loopback only", "explicit start"));
                rows.push(disabled("Isolation · stdio namespace", "required"));
                rows.push(disabled(
                    if self.checks {
                        "Checks · configured"
                    } else {
                        "Checks · disabled"
                    },
                    "launch policy",
                ));
            }
        }
        let title = format!("Engine · {} {}/5 · Left/Right", TABS[tab], tab + 1);
        self.open(&title, rows);
        self.engine_tab = Some(tab);
        self.selected = selected;
    }
}
