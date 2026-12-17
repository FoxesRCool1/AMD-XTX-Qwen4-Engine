use super::*;

// A task-pipe process owns stdin for a single turn. If its peer never
// acknowledges an effect, leave it pending for inspection. A local timeout
// cannot establish whether a remote command actually changed files.
async fn pipe_reply(deadline: Option<Instant>) -> Result<String> {
    let read = || {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        Ok(line)
    };
    if deadline.is_none() {
        return read();
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new().spawn(move || {
        let _ = tx.send(read());
    })?;
    until(deadline, rx).await.context("deadline exceeded")??
}

#[derive(Default)]
pub(super) struct Turn {
    pub reuse: reuse::Turn,
    pub recovery: recovery::Recovery,
    reads: tools::edits::Reads,
}
impl Turn {
    pub async fn group(
        &mut self,
        job: &mut Job<'_>,
        r: wire::Reply,
        round: u64,
        budget: &Budget,
    ) -> Result<Option<Stop>> {
        let db = &mut *job.db;
        let s = &mut *job.s;
        let opt = job.opt;
        let calls = r.calls.into_values().collect::<Vec<_>>();
        let mut batch = vec![
            json!({"role":"assistant","content":r.text,"tool_calls":calls.iter().map(wire::Call::message).collect::<Vec<_>>()}),
        ];
        if opt.stable_tool_results {
            for i in 0..calls.len() {
                // The server's call IDs include a clock. Keep the original
                // for the transport, audit trail and reuse bookkeeping.
                batch[0]["tool_calls"][i]["id"] = json!(format!("call_{}_{round}_{i}", s.turn));
            }
        }
        let args = match calls
            .iter()
            .map(|c| opt.policy.validate(c))
            .collect::<Result<Vec<_>>>()
        {
            Ok(args) => args,
            Err(e) if !s.close_turns => return Err(e),
            Err(_) => {
                let Some(feedback) = self.recovery.invalid(&opt.policy, &calls, batch) else {
                    return Ok(Some(Stop::INVALID));
                };
                s.messages.extend(feedback);
                db.save(s, "round", json!({"invalid":true}), true)?;
                return Ok(None);
            }
        };
        if calls
            .iter()
            .zip(&args)
            .any(|(c, a)| self.recovery.refused(s, c, a))
        {
            return Ok(Some(Stop::REPEAT));
        }
        if budget.expired() {
            return Ok(Some(Stop::TIME));
        }
        // Snapshot before the group. Never expose a fork in the middle
        // of applying a multi-call assistant response.
        if calls.iter().any(|c| {
            matches!(
                c.name.as_str(),
                "apply_patch" | "write_file" | "run_check" | "patch" | "terminal"
            ) || opt.policy.route.risky(&c.name)
                || opt.policy.loaded.iter().any(|t| t.qualified() == c.name)
        }) {
            db.save(s, "before_tools", Value::Null, true)?;
        }
        db.timing.begin_tool();
        let parallel = if opt.experiments.overlap && !opt.policy.remote {
            experiments::overlap(db, s, &calls, &args)?
        } else {
            vec![]
        };
        let mut observed = tools::edits::Reads::new();
        for (i, (c, a)) in calls.iter().zip(args).enumerate() {
            ensure!(!db.cancel.exists(), "cancelled");
            let id = &batch[0]["tool_calls"][i]["id"];
            let mut message = |obj: &workspace::Objects, out: &Value| -> Result<Value> {
                let content = if opt.policy.handles()
                    && let Some(shown) = tools::edits::visible(&c.name, out, &mut observed)
                {
                    shown
                } else if opt.stable_tool_results {
                    stable::content(obj, &c.name, opt.policy.remote, out)?
                } else {
                    out.to_string()
                };
                Ok(json!({"role":"tool","tool_call_id":id,"name":c.name,"content":content}))
            };
            if live::stale() {
                batch.push(message(
                    &db.obj,
                    &json!({"error":"Superseded by user input","executed":false}),
                )?);
                continue;
            }
            if budget.expired() || self.recovery.refused(s, c, &a) {
                let out = json!({"error":"Call refused after deadline or repeated failure","executed":false});
                batch.push(message(&db.obj, &out)?);
                continue;
            }
            if let Some(out) = opt.policy.route.gate(&opt.policy, s, db, c, &a) {
                db.save(
                    s,
                    "tool_gate",
                    json!({"id":c.id,"name":c.name,"output":out}),
                    false,
                )?;
                events::tool(db, s, c, Some(&out)).await;
                batch.push(message(&db.obj, &out)?);
                continue;
            }
            let key = if opt.policy.remote {
                None
            } else {
                tools::read_key(s, &c.name, &a)
            };
            let cached = if let Some(id) = key.as_ref().and_then(|k| s.cache.get(k))
                && let Ok(bytes) = db.obj.read_memo(id)
            {
                let mut out: Value = serde_json::from_slice(&bytes)?;
                out["reused"] = json!(true);
                out["source"] = json!(id);
                Some(out)
            } else {
                self.reuse.lookup(c, &a)
            };
            if let Some(mut out) = cached {
                s.counters.reused += 1;
                db.save(
                    s,
                    "tool_reuse",
                    json!({"id":c.id,"name":c.name,"source":out["source"]}),
                    false,
                )?;
                events::tool(db, s, c, Some(&out)).await;
                self.recovery.observe(s, c, &a, &mut out, true)?;
                batch.push(message(&db.obj, &out)?);
                continue;
            }
            s.pending = Some(c.id.clone());
            db.save(
                s,
                "tool_start",
                json!({"name":c.name,"id":c.id,"input_hash":hash(a.to_string())}),
                false,
            )?;
            events::tool(db, s, c, None).await;
            if live::stale() || db.cancel.exists() {
                s.pending = None;
                let out = json!({"error":"Superseded before dispatch","executed":false});
                db.save(s, "tool_cancelled", json!({"id":c.id}), false)?;
                batch.push(message(&db.obj, &out)?);
                continue;
            }
            s.counters.tools += 1;
            let mut out = if let Some(result) = parallel.get(i) {
                result.clone()
            } else if opt.policy.control_tools && c.name.starts_with("engine_") {
                opt.policy
                    .control
                    .call(&c.name, &a, job.backend, db, s, opt)
                    .await
                    .unwrap_or_else(|e| json!({"error":e.to_string()}))
            } else if opt.policy.route.owns(&c.name) {
                let work = route::run(c, &a, db, s, job.backend, opt);
                until(budget.work, work)
                    .await
                    .unwrap_or_else(|| Err(anyhow::anyhow!("tool deadline")))
                    .unwrap_or_else(|e| json!({"error":format!("{e:#}")}))
            } else if opt.policy.remote {
                use std::io::Write;
                println!("{}", json!({"tool":c.name,"args":a,"id":c.id}));
                std::io::stdout().flush()?;
                let line = pipe_reply(budget.work).await?;
                let v: Value = serde_json::from_str(&line)?;
                ensure!(v["id"] == c.id, "mismatched result");
                v
            } else {
                until(
                    budget.work,
                    tools::execute(&db.obj, s, &opt.policy, &self.reads, c, &a, &mut db.staging),
                )
                .await
                .unwrap_or_else(|| Err(anyhow::anyhow!("tool deadline")))
                .unwrap_or_else(|e| json!({"error":e.to_string()}))
            };
            if c.name == "run_check" {
                evidence(s, db, &c.id, &mut out);
            }
            if let Some(key) = key
                && out.get("error").is_none()
            {
                // A read has no unresolved effects if storing its cache entry fails.
                s.pending = None;
                if let Ok(id) = db.obj.put_memo(&serde_json::to_vec(&out)?) {
                    s.cache.insert(key, id);
                }
            }
            self.reuse.record(c, &a, &out);
            opt.policy.route.done(c, &a, &out);
            s.pending = None;
            db.save(s, "tool_end", json!({"id":c.id,"output":out}), false)?;
            events::tool(db, s, c, Some(&out)).await;
            self.recovery.observe(s, c, &a, &mut out, false)?;
            batch.push(message(&db.obj, &out)?);
        }
        db.timing.end_tool();
        self.reads.append(&mut observed);
        s.messages.extend(batch);
        db.save(s, "round", Value::Null, true)?;
        Ok(None)
    }
}
