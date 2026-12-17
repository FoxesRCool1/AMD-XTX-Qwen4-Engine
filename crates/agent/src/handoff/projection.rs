use super::*;
use inference::MemoryPlanner;

impl Job<'_> {
    pub(super) fn plan_for(&self, b: &Backend, config: &Value) -> Result<budget::Plan> {
        b.plan(
            config,
            self.opt.per_call.min(self.opt.tokens),
            self.opt.reference,
        )
    }

    pub(super) fn project(
        &self,
        s: &mut session::State,
        config: &Value,
        plan: budget::Plan,
    ) -> Result<Value> {
        let p = &self.opt.policy;
        session::validate_messages(&s.messages)?;
        let system = context::local_system(p.handles(), p.skill.as_deref(), config);
        let mut messages = vec![json!({"role":"system","content":system})];
        messages.extend_from_slice(&s.messages);
        // Anchor unrendered pins and attachments without adding a user event.
        s.anchor_pins();
        messages.push(json!({"role":"user","content":"Continue the current task."}));
        media::expand(&self.db.obj, s, &mut messages, config)?;
        s.book.render(&mut messages)?;
        let tools = if config["text_only"] == true {
            ensure!(!p.edit, "text-only target cannot perform the editing task");
            vec![]
        } else {
            p.shown(s)
        };
        let mut req = json!({"messages":messages,"tools":tools,"model":backend::chat_model(config),
            "tool_choice":"auto","max_tokens":plan.output,"stream":self.opt.stream && config["streaming"] != false,
            "seed":self.opt.seed});
        self.opt.configure(&mut req);
        Ok(req)
    }

    pub(super) async fn preflight(&self, target: &Backend) -> Result<(Value, Value)> {
        ensure!(
            !self.opt.policy.remote && self.opt.policy.role.is_none() && self.db.workflow.is_none(),
            "only the session owner can change models"
        );
        let config = self.opt.settings.limit(target.probe().await?)?;
        let plan = self.plan_for(target, &config)?;
        let req = self.project(&mut self.s.clone(), &config, plan)?;
        target.validate_input(&req)?;
        // Local estimate only. A preview must not leak even tokenization text
        // or the names of installed tools to an unapproved endpoint.
        let estimated = serde_json::to_vec(&req)?.len().div_ceil(4);
        let mut before = self.backend.capabilities(self.opt).ok();
        if before.is_none()
            && self.db.selection()?.is_some()
            && matches!(
                tokio::time::timeout(Duration::from_secs(1), self.backend.config()).await,
                Ok(Ok(_))
            )
        {
            before = self.backend.capabilities(self.opt).ok();
        }
        let after = target.capabilities(self.opt)?;
        let mut changed = json!({});
        for (key, row) in after["features"].as_object().unwrap() {
            let old = before
                .as_ref()
                .map(|v| &v["features"][key])
                .unwrap_or(&Value::Null);
            if old["enabled"] != row["enabled"] || old["limit"] != row["limit"] {
                changed[key] = json!({"from":old["enabled"],"to":row["enabled"],
                    "previous_limit":old["limit"],"limit":row["limit"]});
            }
        }
        let memory = backend::resources::Resident(&config).estimate(&[1]).ok();
        let report = json!({"applied":false,"from":self.backend.destination(),"to":target.destination(),
            "model":config["model_id"],"adapter":config["adapter"],"fingerprint":config["fingerprint"],
            "changes":changed,"source_known":before.is_some(),"availability":config["availability"],
            "strategy":if self.backend.is_native() {"sleep private worker first"} else {"isolate, never unload shared workers"},
            "device_bytes":memory.map(|m|m.device_bytes),"plan":plan,"limits":config["limits"],
            "estimate":"local JSON bytes / 4, including continuation and current schemas",
            "cold_prefill_tokens_estimate":estimated,"cold_prefill_ms":null,
            "compaction_required":estimated > plan.usable,"reduce_at_next_turn":context::reduces(estimated,plan.usable),
            "pending":self.s.pending.is_some(),"approval":"--apply permits sending this session to the selected loopback port"});
        Ok((config, report))
    }
}

pub(super) async fn verify(target: &Backend, req: &Value) -> Result<usize> {
    let rendered = target.preview(req).await?;
    let mut remaining = rendered["prompt"]
        .as_str()
        .context("missing target prompt")?;
    // Verify the actual rendered template, including corrections and pin frames.
    // Tool IDs may be omitted by a template, pairing was checked before rendering.
    for msg in req["messages"].as_array().unwrap() {
        let content = &msg["content"];
        let parts = content.as_str().into_iter().chain(
            content
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| p["text"].as_str()),
        );
        for part in parts {
            let part = part.trim();
            if !part.is_empty() {
                remaining = remaining
                    .split_once(part)
                    .context("target template dropped or reordered conversation content")?
                    .1;
            }
        }
        for call in msg["tool_calls"].as_array().into_iter().flatten() {
            let name = call["function"]["name"]
                .as_str()
                .context("missing tool name")?;
            remaining = remaining
                .split_once(name)
                .context("target template dropped a tool request")?
                .1;
        }
    }
    let count = target.rendered_tokens(req, &rendered, None).await?.len();
    ensure!(count > 0, "empty target tokenization");
    Ok(count)
}
