//! Session controls. Never modify a shared worker's allocation.
use super::*;
use session::State;
pub mod native;
mod profiles;

mod values;
pub use values::*;
#[derive(Default)]
pub struct Engine {
    pub config: Value,
    pub rev: u64,
    pub last: Option<Values>,
    pending: Option<Plan>,
    applied: Option<(String, Value)>,
}
#[derive(Clone, Serialize)]
struct Plan {
    id: String,
    session: String,
    branch: String,
    head: i64,
    revision: u64,
    before: Values,
    after: Values,
    capacity: u64,
    reduction: u64,
    scope: &'static str,
    cost: &'static str,
    rollback: &'static str,
}
pub fn reduction(used: u64, reserve: u64, target: u64) -> u64 {
    used.saturating_add(reserve).saturating_sub(target)
}
pub async fn catalog(backend: &Backend) -> Value {
    if matches!(backend, Backend::Replay(_)) {
        return json!({"source":"replay","candidate":null});
    }
    // Reuse normal CLI resolution. Never reveal local path components to a model.
    tokio::task::spawn_blocking(||{
        let source=model::model_source(false);
        match model::default_model(){
            Ok(Some(path))=>json!({"source":source,"candidate":path.file_name(),"verified":false,"requires":"startup validation"}),
            Ok(None)=>json!({"source":source,"candidate":null}),
            Err(_)=>json!({"source":source,"choice":"ambiguous or incompatible candidates, set AMD_ENGINE_MODEL explicitly"}),
        }
    }).await.unwrap_or(Value::Null)
}
impl Engine {
    pub fn reset_session(&mut self) {
        *self = Self {
            config: self.config.take(),
            ..Self::default()
        };
    }
    pub async fn refresh(&mut self, b: &Backend) -> Result<()> {
        self.config = Value::Null;
        self.config = tokio::time::timeout(Duration::from_secs(3), b.config()).await??;
        Ok(())
    }
    fn plan(&self, db: &Store, s: &State, o: &Options, after: Values) -> Result<Plan> {
        let capacity = self.config["seq_ctx"]
            .as_u64()
            .context("engine unavailable")?;
        let limit = after.settings.window.unwrap_or(capacity);
        ensure!(
            after.settings.window.is_none()
                || matches!(limit, 16384 | 32768 | 65536 | 131072 | 262144),
            "choose 16k, 32k, 64k, 128k or 256k"
        );
        ensure!(
            limit <= capacity,
            "backend capacity {capacity}, try context=auto"
        );
        ensure!(
            (1..=262144).contains(&after.output) && after.output + 1536 < limit,
            "output must fit with 1536 safety tokens"
        );
        ensure!(
            after
                .settings
                .temperature
                .is_none_or(|t| (0.0..=2.0).contains(&t)),
            "temperature 0..2"
        );
        ensure!(
            after
                .settings
                .thinking
                .is_none_or(|n| n < after.output && after.effort != "off"),
            "thinking needs effort and room for an answer"
        );
        ensure!(
            !after.settings.swarm
                || (o.policy.edit && o.policy.check.is_some() && o.tokens >= 10 && o.rounds >= 10),
            "swarm needs isolated-edit, --check and role budget"
        );
        let before = Values::read(o);
        let reduction = reduction(
            s.context["occupied"]
                .as_u64()
                .or_else(|| s.context["input"].as_u64())
                .unwrap_or(0),
            after.output + 1536,
            limit,
        );
        let cost = if reduction > 0 {
            "snapshot, compact and prefill"
        } else {
            "next request, possible prefix miss"
        };
        let id =
            hash(json!([db.id, db.branch, db.head, self.rev, before, after, capacity]).to_string())
                [..16]
                .to_owned();
        Ok(Plan {
            id,
            session: db.id.clone(),
            branch: db.branch.clone(),
            head: db.head,
            revision: self.rev,
            before,
            after,
            capacity,
            reduction,
            cost,
            scope: "session, next request",
            rollback: "/engine undo",
        })
    }
    async fn apply(
        &mut self,
        p: Plan,
        db: &mut Store,
        s: &mut State,
        b: &mut Backend,
        o: &mut Options,
    ) -> Result<Value> {
        ensure!(
            p.id == self.plan(db, s, o, p.after.clone())?.id,
            "stale change, plan again"
        );
        let mut next = o.clone();
        p.after.set(&mut next);
        let mut req =
            json!({"messages":[{"role":"user","content":"."}],"max_tokens":next.per_call});
        next.configure(&mut req);
        let preview_supported = self.config["amd_preview"] == true;
        if preview_supported {
            req["amd_preview"] = json!(true);
        }
        let mut readback = Value::Null;
        // Rendering alone is not evidence that the worker accepted sampling options.
        let preview = if matches!(b, Backend::Replay(_)) {
            json!("replay")
        } else {
            let v = tokio::time::timeout(Duration::from_secs(5), b.json("/apply-template", &req))
                .await??;
            ensure!(v["prompt"].is_string(), "missing rendered template");
            if preview_supported {
                let fields = v
                    .get("amd_preview")
                    .context("missing advertised option readback")?;
                ensure!(
                    fields["effort"] == p.after.effort
                        && fields["output"] == p.after.output
                        && fields["capacity"] == p.capacity,
                    "backend options changed, replan"
                );
                if let Some(t) = next.settings.temperature {
                    ensure!(
                        fields["temperature"]
                            .as_f64()
                            .is_some_and(|v| (v - t).abs() < 1e-5),
                        "temperature mismatch"
                    );
                }
                if let Some(n) = next.settings.thinking {
                    ensure!(fields["thinking"] == n, "thinking budget mismatch");
                }
                readback = fields.clone();
                json!("backend options verified")
            } else {
                json!("backend template accepted")
            }
        };
        if p.reduction > 0 {
            Job {
                db,
                s,
                backend: b,
                opt: &next,
            }
            .compact()
            .await?;
        }
        self.last = Some(p.before.clone());
        *o = next;
        self.rev += 1;
        self.pending = None;
        let result = json!({"plan":p,"revision":self.rev,"confirmed":preview,"readback":readback,"next_request":Values::read(o)});
        self.applied = Some((p.id, result.clone()));
        Ok(result)
    }
    pub fn status(&self, o: &Options) -> Value {
        let c = &self.config;
        json!({"revision":self.rev,"settings":Values::read(o),"model":c["model_id"],"profile":c["profile"],"slots":c["seqs"],"capacity":c["seq_ctx"],"kv":c["kv"],"draft_depth":c["spec_depth"],"decision":c["decision_mode"],"vision":c["mmproj"],"replay":c["estimated"]})
    }
    pub async fn command(
        &mut self,
        line: &str,
        db: &mut Store,
        s: &mut State,
        b: &mut Backend,
        o: &mut Options,
    ) -> Result<Option<Value>> {
        let text = line.trim().to_lowercase();
        let fields = match text.as_str() {
            "/engine capabilities" => return Ok(Some(native::capabilities())),
            "/profile" => return Ok(Some(profiles::targets())),
            _ if text.starts_with("/profile ") => {
                self.refresh(b).await?;
                profiles::fields(
                    &text[9..],
                    self.config["seq_ctx"].as_u64().unwrap_or_default(),
                )?
            }
            "spare vram, ich will zocken." | "spare vram, ich will zocken" => {
                return Ok(Some(
                    json!({"offer":"Use /snapshot then /sleep on a private native worker. HTTP workers may be shared."}),
                ));
            }
            "/sleep" | "/wake" => {
                ensure!(b.is_native(), "sleep requires a private native worker");
                ensure!(s.pending.is_none(), "unresolved effect");
                let sleeping = text == "/sleep";
                if sleeping {
                    db.save(s, "before_sleep", Value::Null, true)?;
                }
                b.json(if sleeping { "/sleep" } else { "/resume" }, &json!({}))
                    .await?;
                let health = b.json("/health", &Value::Null).await?;
                ensure!(
                    if sleeping {
                        health["asleep"] == true && health["loaded"] == false
                    } else {
                        health["status"] == "ok"
                            && health["asleep"] != true
                            && health["loaded"].is_boolean()
                    },
                    "verify /health before retry"
                );
                return Ok(Some(health));
            }
            "/engine refresh" => {
                self.refresh(b).await?;
                return Ok(Some(self.status(o)));
            }
            "welche einstellungen sind aktiv?" | "/engine" | "/effort" => {
                if self.config.is_null() {
                    self.refresh(b).await?;
                }
                return Ok(Some(self.status(o)));
            }
            "wie würde ich den swarm einschalten?" => {
                return Ok(Some(
                    json!({"help":"Use /swarm TASK with --mode isolated-edit --check python. P, A, B and C run serially on one slot."}),
                ));
            }
            "warum so viel kontext?" => return Ok(Some(s.context.clone())),
            "mach 64k und effort low." | "mach 64k und effort low" => {
                "context=64k effort=low".to_string()
            }
            "setz den kontext runter." | "setz den kontext runter" => {
                self.refresh(b).await?;
                let window = o
                    .settings
                    .window
                    .or(self.config["seq_ctx"].as_u64())
                    .context("no limit")?;
                format!(
                    "context={}",
                    [262144, 131072, 65536, 32768, 16384]
                        .into_iter()
                        .find(|&n| n < window)
                        .context("already at minimum")?
                )
            }
            "/model" | "wechsle zu meinem lokalen 8b-modell." | "nimm das stärkste modell." => {
                let available = self.refresh(b).await.ok().map(|_| self.status(o));
                return Ok(Some(json!({"available":available,"local":catalog(b).await,
                    "supported":"Qwen4-35B-A3B UD-IQ4_XS pair, no 8B route or quality ranking",
                    "change":"This worker has one startup model. No automatic download or replacement."})));
            }
            _ if text.starts_with("/effort ") => format!("effort={}", &text[8..]),
            _ if text.starts_with("/engine ") => text[8..].to_string(),
            _ => return Ok(None),
        };
        if let Some(id) = fields.strip_prefix("confirm ")
            && let Some((old, row)) = &self.applied
            && old == id
        {
            return Ok(Some(row.clone()));
        }
        self.refresh(b).await?;
        let plan = if let Some(id) = fields.strip_prefix("confirm ") {
            self.pending
                .clone()
                .filter(|p| p.id == id)
                .context("no matching change")?
        } else {
            let mut after = Values::read(o);
            if fields == "undo" {
                after = self.last.clone().context("no previous settings")?
            } else {
                after.edit(fields.strip_prefix("plan ").unwrap_or(&fields))?;
            }
            let p = self.plan(db, s, o, after)?;
            if p.reduction > 0 || fields.starts_with("plan ") {
                self.pending = Some(p.clone());
                return Ok(Some(
                    json!({"preview":p,"confirm":format!("/engine confirm {}",p.id),"alternative":"Keep current settings or lower output"}),
                ));
            }
            p
        };
        Ok(Some(self.apply(plan, db, s, b, o).await?))
    }
}
#[test]
fn budget_example() {
    assert_eq!(reduction(46 * 1024, 4096, 32768), 18 * 1024);
}
