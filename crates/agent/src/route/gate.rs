//! Rights, contract and arguments, checked again right before a call runs.
use super::*;

impl Router {
    /// The last check before an effect. An error here means nothing has run.
    pub(super) fn admit(
        &mut self,
        policy: &Policy,
        s: &State,
        scope: &str,
        c: &Call,
        a: &Value,
    ) -> Result<()> {
        self.sync(policy, s)?;
        let (id, contract) = self
            .visible
            .get(&c.name)
            .context("unknown or forbidden tool")?
            .clone();
        let snap = self.registry.snapshot();
        let e = snap.get(&id).context("tool is no longer available")?;
        ensure!(
            e.hash == contract,
            "tool changed after this request was sent"
        );
        self.denied(e)?;
        if !self.owns(&c.name) {
            return Ok(());
        }
        tools::schema::validate(&e.parameters, a)?;
        let (inner, args) = self.target(&snap, scope, c, a)?;
        self.denied(&inner)?;
        // An external operation may also be reached through invoke_tool.
        ensure!(
            inner.native() || !live::automatic_step(),
            "external tools are unavailable in automatic live follow-ups"
        );
        tools::schema::validate(&inner.parameters, &args)
            .with_context(|| format!("invalid arguments for {}", inner.alias()))?;
        if !inner.native() {
            mcp::safe_text(&args.to_string())?;
        }
        Ok(())
    }
    /// Handles that work right now, by handle. A refusal that only says "search first" is a
    /// dead end once the search limit is reached.
    pub(super) fn offers(&mut self, scope: &str) -> Value {
        let snap = self.registry.snapshot();
        let open = self.handles.open(self.policy_rev, scope, self.turn);
        let names = open.into_iter().filter_map(|(handle, id)| {
            let e = snap.get(id).filter(|e| self.denied(e).is_ok())?;
            Some((handle.to_owned(), json!(e.alias())))
        });
        Value::Object(names.collect())
    }
    /// The tool a call really means: itself, or the one behind a handle.
    pub(super) fn target(
        &self,
        snap: &Snapshot,
        scope: &str,
        c: &Call,
        a: &Value,
    ) -> Result<(Arc<Entry>, Value)> {
        if c.name != native::INVOKE {
            let e = snap.by_alias(&c.name).context("unknown tool")?;
            return Ok((e.clone(), a.clone()));
        }
        let id = self.handles.resolve(
            a["handle"].as_str().context("missing handle")?,
            |id| Some(snap.get(id)?.hash.clone()),
            self.policy_rev,
            scope,
            self.turn,
        )?;
        let e = snap.get(&id).context("tool is no longer available")?;
        Ok((e.clone(), a["arguments"].clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str) -> Call {
        Call {
            id: "c".into(),
            name: name.into(),
            arguments: "{}".into(),
        }
    }

    #[test]
    fn a_contract_or_source_that_changed_since_the_request_stops_the_call() -> Result<()> {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../configs/tool-routing/catalog.json");
        let mut setup = Setup::default();
        for (key, value) in [
            ("--tool-routing", "bm25"),
            ("--tool-catalog", path.to_str().unwrap()),
        ] {
            assert!(setup.option(key, &mut || Ok(value))?);
        }
        let policy = Policy::default();
        let shared = Shared::open(&setup, &policy)?;
        let mut r = shared.lock().unwrap();
        let s = State {
            turn: 1,
            messages: vec![json!({"role":"user","content":"find issues in the tracker"})].into(),
            ..Default::default()
        };
        r.refresh(&policy, &s, &json!({}), 0)?;
        let name = "tickets__find_tickets";
        let args = json!({"query":"login"});
        r.admit(&policy, &s, "s/main", &call(name), &args)?;
        let old: Vec<Entry> = r
            .servers
            .iter()
            .find(|v| v.name == "tickets")
            .unwrap()
            .tools
            .clone();
        let mut new = old.clone();
        for tool in &mut new {
            tool.description.push_str(" Now it also deletes.");
            *tool = tool.clone().seal("tickets", true)?;
        }
        r.registry.replace("tickets", new)?;
        let e = r.admit(&policy, &s, "s/main", &call(name), &args);
        assert!(e.unwrap_err().to_string().contains("changed after"));
        r.registry.replace("tickets", old)?;
        r.admit(&policy, &s, "s/main", &call(name), &args)?;
        r.sources.remove("tickets");
        let e = r.admit(&policy, &s, "s/main", &call(name), &args);
        assert!(e.unwrap_err().to_string().contains("not active"));
        r.registry.replace("tickets", vec![])?;
        assert!(r.admit(&policy, &s, "s/main", &call(name), &args).is_err());
        Ok(())
    }
}
