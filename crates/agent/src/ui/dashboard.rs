//! Dashboard projections use snapshots only. Missing observations stay missing.
use super::*;
use settings::display;

pub(super) enum View {
    Status(Value),
    Context,
    Swarm,
    Role(String),
}

struct Rows {
    width: usize,
    items: Vec<(String, String)>,
}
impl Rows {
    fn new(width: usize) -> Self {
        Self {
            width: width.saturating_sub(4).max(1),
            items: vec![],
        }
    }
    fn text(&mut self, label: impl AsRef<str>) {
        for line in render::wrap(label.as_ref(), self.width) {
            self.items.push((line, String::new()));
        }
    }
    fn action(&mut self, label: &str, id: &str) {
        self.items.push((label.into(), id.into()));
    }
    fn raw(&mut self, label: &str, v: &Value) {
        if v.is_null() {
            return;
        }
        self.text(label);
        self.text(serde_json::to_string_pretty(v).unwrap_or_default());
    }
    fn meter(&mut self, label: &str, n: Option<u64>, limit: Option<u64>) {
        match (n, limit) {
            (Some(n), Some(limit)) if limit > 0 && n <= limit => {
                let width = self.width.saturating_sub(38).clamp(6, 24);
                let ratio = n as f64 / limit as f64;
                let fill = (ratio * width as f64).round() as usize;
                self.text(format!(
                    "{label} [{}{}] {n}/{limit} {:.1}%",
                    "#".repeat(fill),
                    "-".repeat(width - fill),
                    ratio * 100.
                ));
            }
            _ => self.text(format!("{label}  -")),
        }
    }
}
fn number(v: &Value) -> String {
    v.as_f64()
        .filter(|n| n.is_finite() && *n >= 0.)
        .map_or_else(|| "-".into(), |n| format!("{n:.1}"))
}
fn trend(values: &VecDeque<f64>) -> String {
    let peak = values.iter().copied().fold(0., f64::max);
    if peak <= 0. {
        return "-".to_string();
    }
    values
        .iter()
        .map(|n| b" .:-=+*#%@"[(n / peak * 9.).round().clamp(0., 9.) as usize] as char)
        .collect()
}
impl Ui {
    pub(super) fn show_dashboard(&mut self, view: View) {
        self.open("Dashboard", vec![]);
        self.dashboard = Some(view);
        self.update_dashboard();
    }
    pub(super) fn update_dashboard(&mut self) {
        let Some(view) = &self.dashboard else { return };
        let mut rows = Rows::new(self.w);
        self.panel = match view {
            View::Status(proof) => {
                self.telemetry(&mut rows, proof);
                if self.running {
                    "Status · active job"
                } else {
                    "Status · last completion"
                }
            }
            View::Context => {
                self.context_rows(&mut rows);
                "Context · F3"
            }
            View::Swarm => {
                self.swarm_rows(&mut rows);
                if self.running {
                    "Swarm · running"
                } else {
                    "Swarm · F4"
                }
            }
            View::Role(id) => {
                rows.text(format!("Workspace branch {id}"));
                rows.action("Back to dashboard", "/swarm");
                let r = &self.roles[id];
                rows.text(format!(
                    "{} · {}",
                    display(&r["task"]),
                    display(&r["activity"])
                ));
                rows.text(format!(
                    "Model {} · effort {}",
                    display(&r["request"]["model"]),
                    display(&r["request"]["effort"])
                ));
                rows.text(format!("Snapshot {}", display(&r["request"]["workspace"])));
                rows.text("Public output · last 16 KiB");
                rows.text(display(&r["output"]));
                rows.raw("Last tool", &r["last_tool"]);
                rows.raw("Last usage", &r["usage"]);
                "Role details"
            }
        }
        .into();
        // Resizing or streaming can move actions under the selection.
        let old = self
            .matches()
            .get(self.selected)
            .map(|(_, action)| action.clone());
        self.items = rows.items;
        let choices = self.matches();
        self.selected = match old {
            Some(id) if !id.is_empty() => choices
                .iter()
                .position(|(_, a)| a == &id)
                .unwrap_or_default(),
            _ => self.selected.min(choices.len().saturating_sub(1)),
        };
    }
    fn telemetry(&self, rows: &mut Rows, proof: &Value) {
        let m = &self.metrics;
        let c = &self.config;
        rows.text(format!(
            "Proof at open · {}{}",
            display(&proof["result"]),
            if proof["historical"] == true {
                " (historical)"
            } else {
                ""
            }
        ));
        if let Some(note) = output::incomplete(proof) {
            rows.text(note);
        }
        let source = if m["source"] == "replay" || c["estimated"] == true {
            "REPLAY · fixture"
        } else if m.is_null() {
            "No completion yet"
        } else {
            "Last completion"
        };
        rows.text(format!(
            "{source} · {} slots · {}",
            display(&c["seqs"]),
            display(&c["profile"])
        ));
        rows.text(format!(
            "Decode {} tok/s · prefill {} tok/s",
            number(&m["decode"]),
            number(&m["prefill"])
        ));
        rows.text(format!(
            "Recent decode, relative to peak  {}",
            trend(&self.decode_history)
        ));
        rows.text(format!(
            "First text {} ms · elapsed {} ms",
            number(&m["visible_ms"]),
            number(&m["wall_ms"])
        ));
        rows.text(format!(
            "End-to-end {} tok/s · {} rounds/s",
            number(&m["end_to_end"]),
            number(&m["rounds_per_s"])
        ));
        rows.text(format!(
            "Output {} · session generated {}",
            display(&m["output"]),
            self.generated
        ));
        rows.meter("MTP accepted", m["accepted"].as_u64(), m["drafts"].as_u64());
        rows.meter("Prefix reuse", m["cached"].as_u64(), m["input"].as_u64());
        rows.text(format!(
            "Last cached tokens {} · KV {}",
            display(&m["cached"]),
            display(&c["kv"])
        ));
        rows.text(format!(
            "Host KV {} bytes · checkpoint cap {} bytes",
            display(&c["resident_host_kv_bytes"]),
            display(&c["checkpoint_capacity_bytes"])
        ));
        rows.text("GPU memory, energy and temperature · unreported");
        rows.text(format!(
            "Requested effort {} · preview {}",
            self.values.as_ref().map_or("-", |v| &v.effort),
            display(&self.readback["effort"])
        ));
        rows.text(format!(
            "Last probe · {} · inference untested by probe",
            display(&c["availability"]["state"])
        ));
        rows.action("Inspect context", "/context");
        rows.action("Inspect roles", "/swarm");
        rows.raw("Status proof", proof);
        rows.raw("Last completion", m);
    }
    fn context_rows(&self, rows: &mut Rows) {
        let ctx = &self.context;
        let cap = ctx["window"]
            .as_u64()
            .or_else(|| self.values.as_ref()?.settings.window)
            .or_else(|| self.config["seq_ctx"].as_u64());
        let count = ctx["input"].as_u64();
        let reserve = ctx["reserve"].as_u64();
        let free = ctx["free"]
            .as_u64()
            .or_else(|| cap?.checked_sub(count?)?.checked_sub(reserve?));
        rows.text(
            if ctx["estimated"] == true || self.config["estimated"] == true {
                "REPLAY · byte estimate"
            } else if count.is_some() {
                "Rendered prompt · last request"
            } else {
                "No prompt measured"
            },
        );
        rows.meter("Prompt", count, cap);
        rows.text(format!(
            "Reserve {} · free {} · stage {}",
            display(&ctx["reserve"]),
            free.map_or("-".into(), |n| n.to_string()),
            display(&ctx["stage"])
        ));
        rows.text(format!(
            "Last total {} · reused prefix {}",
            display(&ctx["occupied"]),
            display(&self.metrics["cached"])
        ));
        rows.action("Bookmark now", "/snapshot");
        rows.action("Compact · keep source revision", "/compact");
        rows.action("Protect instruction", "/pin ");
        rows.action("Manage attachments", "/attachments");
        rows.action("Inspect or omit tool output", "/context results");
        if let Some(id) = ctx["last"]["source"].as_i64() {
            rows.action(
                &format!("Restore #{id} before compaction"),
                &format!("/restore {id}"),
            );
        }
        if let Some(map) = ctx["categories"]["estimated_text_tokens"].as_object() {
            rows.text("Text estimates · four bytes per token");
            for (name, n) in map {
                rows.text(format!("  {name}  {}", display(n)));
            }
        }
        rows.text(format!(
            "Skill within system · {} estimated",
            display(&ctx["skill_estimate_within_system"])
        ));
        rows.text(format!(
            "MCP prompt delta · {}",
            display(&ctx["mcp"]["delta"])
        ));
        rows.text("Template overhead and source split · unreported");
        rows.raw("Prompt details", ctx);
    }
    fn swarm_rows(&self, rows: &mut Rows) {
        let settings = self.values.as_ref();
        rows.text(format!(
            "4 logical roles · {} worker slot{} · {}",
            display(&self.config["seqs"]),
            if self.config["seqs"] == 1 { "" } else { "s" },
            if self.config["seqs"] == 1 {
                "serial"
            } else {
                "scheduler chooses width"
            }
        ));
        rows.text("Processes and occupied slots · unreported");
        for (role, title) in [
            ("P", "Contract"),
            ("A", "Implementation"),
            ("B", "Independent tests"),
            ("C", "Review"),
        ] {
            let lane = self.roles.as_object().and_then(|all| {
                all.iter()
                    .find(|(k, _)| k.starts_with("role-") && k.ends_with(&format!("_{role}")))
            });
            if let Some((id, data)) = lane {
                rows.action(
                    &format!(
                        "{role} {title} · {} · {} tokens · {} tok/s",
                        display(&data["activity"]),
                        display(&data["generated"]),
                        number(&data["usage"]["decode"])
                    ),
                    &format!("/role {id}"),
                );
            } else {
                rows.text(format!("{role} {title} · no events"));
            }
        }
        let last = &self.roles["last_review"];
        rows.text(format!(
            "Last width {} · aggregate {} tok/s · elapsed {} ms",
            display(&last["width"]),
            number(&last["aggregate_tok_s"]),
            number(&last["wall_ms"])
        ));
        rows.text(format!(
            "Last workflow check · {}",
            match last["final"]["passed"].as_bool() {
                Some(true) => "passed",
                Some(false) => "failed",
                None => "-",
            }
        ));
        if let Some(reason) = self.roles["error"].as_str() {
            rows.text(format!("Stopped · {reason}"));
        }
        if self.edits && self.checks && self.role_budget {
            rows.action("Start reviewed task", "/swarm ");
        } else {
            rows.text("Start disabled · needs edit, check and role budget");
        }
        rows.action("Inspect isolated changes", "/diff");
        if settings.is_some_and(|s| s.settings.swarm) {
            rows.action(
                "Disable future delegations · preview",
                "/engine plan swarm=off",
            );
        }
        rows.text("Esc closes panel · Ctrl+C stops active job");
        rows.text("Pause, reassign and takeover · no scheduler API");
    }
}
