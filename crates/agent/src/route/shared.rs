//! The handle every part of the agent holds. Empty means routing is off.
use super::*;
use std::sync::MutexGuard;

#[derive(Clone, Default)]
pub struct Shared(pub(super) Option<Arc<Mutex<Router>>>);

impl Shared {
    pub(super) fn lock(&self) -> Option<MutexGuard<'_, Router>> {
        Some(self.0.as_ref()?.lock().unwrap_or_else(|e| e.into_inner()))
    }
    pub fn on(&self) -> bool {
        self.0.is_some()
    }
    pub fn request(
        &self,
        policy: &Policy,
        s: &State,
        db: &mut Store,
        config: &Value,
        round: u64,
    ) -> Result<Value> {
        let Some(mut r) = self.lock() else {
            return Ok(json!(policy.schemas_for(s)));
        };
        r.revoked = setup::revoked(&db.cancel);
        let mut event = r.refresh(policy, s, config, round)?;
        event["session"] = json!(db.id);
        event["branch"] = json!(db.branch);
        let tools = json!(r.tools);
        drop(r);
        db.save(s, "tool_route", event, false)?;
        Ok(tools)
    }
    pub fn shown(&self) -> Option<Vec<Value>> {
        self.lock()?.tools.clone()
    }
    /// `Ok(true)`: a routed tool this request declared. `Ok(false)`: the ordinary check applies.
    pub fn declared(&self, name: &str) -> Result<bool> {
        let Some(r) = self.lock() else {
            return Ok(false);
        };
        if r.show == Show::Fixed {
            return Ok(false);
        }
        ensure!(r.visible.contains_key(name), "unknown or forbidden tool");
        Ok(r.owns(name))
    }
    pub fn owns(&self, name: &str) -> bool {
        self.lock().is_some_and(|r| r.owns(name))
    }
    /// Could this call have an effect outside the conversation?
    pub fn risky(&self, name: &str) -> bool {
        self.lock().is_some_and(|mut r| {
            let snap = r.registry.snapshot();
            r.owns(name)
                && (name == native::INVOKE || snap.by_alias(name).is_some_and(|e| e.writes()))
        })
    }
    /// A finished answer for a call that must not run: refused, or delivered twice.
    pub fn gate(
        &self,
        policy: &Policy,
        s: &State,
        db: &Store,
        c: &Call,
        a: &Value,
    ) -> Option<Value> {
        let mut r = self.lock()?;
        if r.show == Show::Fixed {
            return None;
        }
        if let Some((digest, out)) = r.executed.get(&c.id) {
            return Some(if *digest == hash(json!([c.name, a]).to_string()) {
                let mut out = out.clone();
                out["duplicate"] = json!(true);
                out
            } else {
                json!({"error":"call ID was already used for another call","executed":false})
            });
        }
        r.revoked = setup::revoked(&db.cancel);
        let scope = format!("{}/{}", db.id, db.branch);
        let e = r.admit(policy, s, &scope, c, a).err()?;
        let mut out = json!({"error":format!("{e:#}"),"executed":false});
        if c.name == native::INVOKE {
            out["usable_handles"] = r.offers(&scope);
        }
        Some(out)
    }
    pub fn done(&self, c: &Call, a: &Value, out: &Value) {
        let Some(mut r) = self.lock() else { return };
        if c.name != native::SEARCH && out.get("error").is_none() {
            r.expansions = 0;
        }
        r.executed.insert(
            c.id.clone(),
            (hash(json!([c.name, a]).to_string()), out.clone()),
        );
    }
    pub fn question(&self) -> Option<String> {
        self.lock()?.question.take()
    }
    /// Replace the tools of every connected server in one step each.
    pub fn connect(&self, servers: BTreeMap<String, Vec<Entry>>) -> Result<()> {
        let Some(mut r) = self.lock() else {
            return Ok(());
        };
        let old: Vec<_> = r
            .sources
            .iter()
            .filter(|s| s.starts_with("mcp.") && !servers.contains_key(*s))
            .cloned()
            .collect();
        for name in old {
            r.registry.replace(&name, vec![])?;
            r.sources.remove(&name);
        }
        for (name, tools) in servers {
            r.registry.replace(&name, tools)?;
            r.sources.insert(name);
        }
        Ok(())
    }
    /// Another session: nothing chosen, issued or connected before may reach it.
    pub fn leave(&self) -> Result<()> {
        self.connect(BTreeMap::new())?;
        if let Some(mut r) = self.lock() {
            r.chosen.clear();
            r.handles.clear();
            r.found.clear();
            r.searched.clear();
            r.executed.clear();
            r.expansions = 0;
            r.question = None;
            r.tools = None;
            r.turn = 0;
            r.chosen_for = json!("none");
        }
        Ok(())
    }
    // Keep permissions and completed execution IDs. Force a fresh ranking.
    pub fn change_model(&self) {
        if let Some(mut r) = self.lock() {
            r.chosen.clear();
            r.visible.clear();
            r.tools = None;
            r.chosen_for = Value::Null;
            r.previous = None;
            r.turn = 0;
        }
    }
    pub fn set_previous(&self, fields: Option<String>) {
        if let Some(mut r) = self.lock() {
            r.previous = fields;
        }
    }
}
