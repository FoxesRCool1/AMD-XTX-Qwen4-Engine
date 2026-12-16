//! What tool routing adds to the chat dispatcher.
use super::*;
use chat::Chat;
use intent::Intent;

impl Chat {
    /// `engine_restore` goes back to the settings before the last change.
    pub fn prior_settings(&self) {
        let last = self.engine.last.as_ref();
        self.opts.policy.route.set_previous(last.map(restore));
    }

    /// The tools of every connected server become searchable. Calls still need their approval.
    pub async fn offer_tools(&self) -> Result<()> {
        if self.opts.policy.route.on() {
            self.opts.policy.route.connect(self.mcp.tools().await?)?;
        }
        Ok(())
    }

    /// Requests the host answers itself. `None` sends the line on.
    pub async fn intent(&mut self, cmd: &str, arg: &str, line: &str) -> Result<Option<Value>> {
        let text = match cmd {
            "/run" => arg,
            _ if !chat::command_line(line) => line,
            _ => return Ok(None),
        };
        let Self {
            db,
            s,
            backend,
            opts,
            engine,
            ..
        } = self;
        if opts.reference || opts.policy.remote {
            return Ok(None);
        }
        Ok(match intent::classify(text) {
            Some(Intent::Free) => Some(free(engine, s, backend).await?),
            Some(Intent::Explain(topic)) => Some(explain(topic)),
            Some(Intent::Configure(fields)) => {
                let line = format!("/engine {fields}");
                engine.command(&line, db, s, backend, opts).await?
            }
            Some(Intent::Swarm) => {
                ensure!(!s.task.is_empty(), "no task yet, use /swarm TASK");
                let task = s.task.clone();
                // One workflow for one task. No setting changes, so nothing to restore.
                let mut data = Job {
                    db,
                    s,
                    opt: opts,
                    backend,
                }
                .reviewed_task(&self.root, &task, false)
                .await?;
                data["scope"] = json!("this task only");
                Some(data)
            }
            _ => None,
        })
    }
}

async fn free(
    engine: &mut control::Engine,
    s: &session::State,
    backend: &Backend,
) -> Result<Value> {
    let c = &s.context;
    if c["window"].is_u64() {
        return Ok(json!({"context":{"window":c["window"],"used":c["input"],
            "reserved_for_reply":c["reserve"],"free":c["free"],"stage":c["stage"],
            "as_of":"last request"},"model_calls":0}));
    }
    engine.refresh(backend).await?;
    Ok(
        json!({"context":{"window":engine.config["seq_ctx"],"used":0,
        "as_of":"no request in this session yet"},"model_calls":0}),
    )
}

fn restore(v: &control::Values) -> String {
    let or = |v: Option<String>| v.unwrap_or_else(|| "auto".into());
    format!(
        "effort={} output={} context={} temperature={} thinking={}",
        v.effort,
        v.output,
        or(v.settings.window.map(|n| n.to_string())),
        or(v.settings.temperature.map(|n| n.to_string())),
        or(v.settings.thinking.map(|n| n.to_string()))
    )
}

fn explain(topic: &str) -> Value {
    let help = match topic {
        "swarm" => {
            "Use /swarm TASK with --mode isolated-edit and --check python. Four roles work on that one task, one after the other on a single slot."
        }
        "effort" => "Use /effort low, high, xhigh, off or auto. It applies from the next request.",
        _ => {
            "Use /engine context=64k. If the conversation no longer fits, you get a preview and confirm it with /engine confirm ID. /engine undo goes back."
        }
    };
    json!({"help":help,"changed":false,"model_calls":0})
}
