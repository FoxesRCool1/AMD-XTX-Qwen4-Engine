//! One owner, one publication. The old binding remains authoritative through
//! the last network await. The candidate never runs the agent loop.
use super::*;
use inference::{Lifecycle, Power};
mod projection;

#[derive(Clone, Copy)]
pub(crate) struct Request {
    port: std::num::NonZeroU16,
    format: Option<backend::Format>,
    pub apply: bool,
}

impl Request {
    pub fn parse(arg: &str) -> Result<Self> {
        let usage = "model-switch PORT [engine|messages] [--dry-run|--apply]";
        let mut words = arg.split_whitespace();
        let port = words.next().context(usage)?.parse().context(usage)?;
        let mut format = None;
        let mut mode = None;
        for word in words {
            match word {
                "--apply" | "--dry-run" if mode.is_none() => mode = Some(word),
                _ if format.is_none() => format = Some(word.parse().context(usage)?),
                _ => bail!(usage),
            }
        }
        Ok(Self {
            port,
            format,
            apply: mode == Some("--apply"),
        })
    }
}

// A completed harness result may still be awaiting publication. Its token
// belongs to the job, not to the adapter whose stream requested it.
pub(crate) struct Receipt<'a> {
    pub call: &'a str,
    pub pair: &'a [Value],
}

impl Job<'_> {
    pub(crate) async fn change_model(
        &mut self,
        request: Request,
        receipt: Option<Receipt<'_>>,
    ) -> Result<Value> {
        let timeout = Duration::from_secs(self.opt.seconds.min(120));
        let mut target = Backend::http_adapter(request.port.get(), request.format);
        target.restrict_tools(self.backend.no_tools());
        target.set_rendering(self.backend.rendering());
        let cancel = self.db.cancel.clone();
        let candidate = if request.apply {
            interruptible(&cancel, timeout, self.preflight(&target)).await?
        } else {
            tokio::time::timeout(timeout, self.preflight(&target)).await??
        };
        let (config, mut report) = candidate;
        if !request.apply {
            return Ok(report);
        }
        self.check_stop()?;
        let source = self.db.head;
        let mut saved = self.db.recovery_point(receipt.as_ref().map(|r| r.call))?;
        let private = self.backend.is_native();
        let old = if private {
            Some(self.backend.probe().await?)
        } else {
            None
        };
        let sleep = old
            .as_ref()
            .is_some_and(|c| c["availability"]["state"] != "asleep");
        if let Some(old) = &old {
            ensure!(
                matches!(
                    old["availability"]["state"].as_str(),
                    Some("loaded" | "unloaded" | "asleep" | "load refused")
                ),
                "private worker busy or unknown, retry when idle"
            );
        }
        self.check_stop()?;
        // Never unload a loopback worker, even when health currently says idle.
        let result = interruptible(&cancel, timeout, async {
            if sleep {
                let health = self.backend.set_power(Power::Sleep).await?;
                ensure!(
                    health["asleep"] == true && health["loaded"] == false && health["pending"] == 0,
                    "private worker did not confirm release"
                );
            }
            self.check_stop()?;
            target.test_load(&config).await?;
            confirm(&target, &config).await?;
            self.check_stop()?;
            let plan = self.plan_for(&target, &config)?;
            let mut projected = saved.clone();
            if let Some(r) = &receipt {
                projected.messages.extend(r.pair.iter().cloned());
            }
            let req = self.project(&mut projected, &config, plan)?;
            let count = projection::verify(&target, &req).await?;
            plan.check(count)
                .context("switch cancelled, compact on the current model or reduce --per-call")?;
            confirm(&target, &config).await?;
            self.check_stop()?;
            // STEER and PIN use their normal journal path before any further
            // dispatch. No await is allowed between this check and publication.
            ensure!(
                self.db.head == source,
                "session advanced during model switch"
            );
            let selection = target.selection()?;
            let binding = selection.fingerprint.clone();
            let stable = self.db.settled_at(source)?.0 == source;
            let data = json!({"target":selection,"binding":binding,"source":source,
                "cold_prefill_tokens":count,"pending":saved.pending});
            invalidate(&mut saved, &binding);
            self.db.save(&saved, "model_switch", data, stable)?;
            target.pin_selection(&selection);
            self.backend.retire();
            *self.backend = target;
            // Keep any just-completed tool mutation in memory until tool_end.
            invalidate(self.s, &binding);
            self.db.prefix = Default::default();
            self.db.side_header = None;
            self.db.side_thread = Default::default();
            self.opt.policy.route.change_model();
            report["epoch"] = json!(self.db.head);
            report["applied"] = json!(true);
            report["cold_prefill_tokens"] = json!(count);
            report["compaction_required"] = json!(count > plan.usable);
            Ok::<_, anyhow::Error>(report)
        })
        .await;
        if result.is_err() && sleep && self.check_stop().is_ok() {
            let rollback = interruptible(&cancel, timeout, async {
                self.backend.set_power(Power::Wake).await?;
                let prior = self.backend.config().await?;
                if old.as_ref().unwrap()["availability"]["loaded"] == true {
                    self.backend.test_load(&prior).await?;
                }
                Ok::<_, anyhow::Error>(())
            })
            .await;
            if let Err(e) = rollback {
                self.backend.retire();
                return result.with_context(|| format!(
                    "rollback failed ({e:#}), paused at event {source}. Reopen the session with a healthy model"
                ));
            }
        }
        result
    }

    fn check_stop(&self) -> Result<()> {
        ensure!(
            !live::stopped() && !self.db.cancel.exists() && !signals::ended(),
            "model switch cancelled, STOP remains active"
        );
        Ok(())
    }
}

// Cancellation must also interrupt a stalled discovery or synthetic probe.
// STOP never starts a rollback generation. A sleeping worker stays paused.
async fn interruptible<T>(
    cancel: &Path,
    timeout: Duration,
    work: impl Future<Output = Result<T>>,
) -> Result<T> {
    tokio::select! {
        biased;
        _ = async {
            while !live::stopped() && !cancel.exists() {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        } => Err(inference::Failure::Cancelled.into()),
        r = tokio::time::timeout(timeout, work) => r?,
    }
}

fn invalidate(state: &mut session::State, binding: &str) {
    state.context = json!({"last":state.context["last"],"origins":state.context["origins"]});
    state.decision = Value::Null;
    state.binding = Some(binding.to_owned());
}

async fn confirm(target: &Backend, config: &Value) -> Result<()> {
    ensure!(
        target.config().await?["fingerprint"] == config["fingerprint"],
        "target reloaded during model switch"
    );
    Ok(())
}
