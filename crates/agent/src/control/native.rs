//! Model-originated settings are proposals only. The tool cannot call the
//! user command dispatcher or create a confirmation. Rebind the preview to
//! the committed turn, after any tool effects, before showing it to the user.
use super::*;
use std::sync::{Arc, Mutex};

#[derive(Default, Clone)]
pub struct Proposals {
    inner: Arc<Mutex<Option<(Plan, bool)>>>,
    pub revision: u64,
}
pub fn schemas() -> Vec<Value> {
    [
        ("engine_status","Read session settings and the worker limits.",None),
        ("engine_capabilities","List settings, scopes and available controls.",None),
        ("engine_models","List the model available on this worker.",None),
        ("engine_plan","Validate space-separated settings such as effort=low context=64k.",Some("settings")),
        ("engine_apply","Request host review of a plan. Never counts as user approval.",Some("id"))
    ].into_iter().map(|(name,desc,arg)|{
        let mut properties=json!({});
        if let Some(key)=arg{properties[key]=json!({"type":"string"});}
        json!({"type":"function","function":{"name":name,"description":desc,"parameters":{"type":"object","properties":properties,"required":arg.into_iter().collect::<Vec<_>>(),"additionalProperties":false}}})
    }).collect()
}
impl Proposals {
    pub async fn call(
        &self,
        name: &str,
        a: &Value,
        b: &Backend,
        db: &Store,
        s: &State,
        o: &Options,
    ) -> Result<Value> {
        ensure!(
            !o.policy.remote && o.policy.role.is_none(),
            "unavailable in role"
        );
        let mut engine = Engine {
            rev: self.revision,
            ..Default::default()
        };
        engine.refresh(b).await?;
        Ok(match name {
            "engine_status" => engine.status(o),
            "engine_models" => {
                json!({"local":b.catalog().await,"worker":engine.config["model_id"],"profile":engine.config["profile"],"switch":"startup only"})
            }
            "engine_capabilities" => capabilities(),
            "engine_plan" => {
                let mut after = Values::read(o);
                after.edit(a["settings"].as_str().context("missing settings")?)?;
                let plan = engine.plan(db, s, o, after)?;
                *self.inner.lock().unwrap() = Some((plan.clone(), false));
                json!({"preview":plan})
            }
            "engine_apply" => {
                let mut slot = self.inner.lock().unwrap();
                let (p, queued) = slot.as_mut().context("plan first")?;
                ensure!(
                    p.id == a["id"]
                        && p.session == db.id
                        && p.branch == db.branch
                        && p.revision == self.revision,
                    "stale plan"
                );
                *queued = true;
                json!({"queued_for_host_review":true,"applied":false})
            }
            _ => bail!("unknown control"),
        })
    }
}
pub fn capabilities() -> Value {
    json!({"session":{"effort":LEVELS,"context_ki":crate::budget::WINDOWS_KI,"temperature":[0,2],"output":[1,crate::budget::MAX_OUTPUT],"thinking":"0..output-1, thinking on","swarm":"requires edit and checks"},
        "startup_only":["model","KV","MTP","draft depth","VRAM budget","checkpoint","decision model","tool rights"],
        "actions":["/engine","/swarm","/context","/skills","/mcp","/permissions"],
        "scope":"session, next request","source":"host options, limited by worker seq_ctx"})
}
impl Engine {
    pub async fn handoff(
        &mut self,
        db: &Store,
        s: &State,
        b: &Backend,
        o: &Options,
    ) -> Result<Option<Value>> {
        let Some((proposal, true)) = o.policy.control.inner.lock().unwrap().take() else {
            return Ok(None);
        };
        self.refresh(b).await?;
        ensure!(
            proposal.revision == self.rev
                && proposal.session == db.id
                && proposal.branch == db.branch,
            "stale proposal"
        );
        let plan = self.plan(db, s, o, proposal.after)?;
        self.pending = Some(plan.clone());
        Ok(Some(
            json!({"origin":"model","preview":plan,"confirm":format!("/engine confirm {}",plan.id)}),
        ))
    }
}
