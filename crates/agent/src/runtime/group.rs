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

// An unacknowledged effect must leave its journal intent open. The next
// drive will require reconciliation instead of offering a model retry.
fn outcome(result: Option<Result<Value>>, external: bool) -> Result<Value> {
    match result {
        Some(Ok(out)) => Ok(out),
        Some(Err(e)) if Failure::classify(&e) == Some(Failure::UncertainEffect) => Err(e),
        Some(Err(e)) => Ok(json!({"error":format!("{e:#}")})),
        None if external => Err(Failure::UncertainEffect.into()),
        None => Ok(json!({"error":"tool deadline"})),
    }
}

// Without a dependency protocol only snapshot reads can be proven
// independent. Other actions need a fresh response after result delivery.
fn independent(c: &wire::Call) -> bool {
    matches!(
        c.name.as_str(),
        "read_range"
            | "list_files"
            | "search"
            | "git_diff"
            | "document_read"
            | "document_search"
            | "read"
    )
}

#[derive(Default)]
pub(super) struct Turn {
    prepared: Option<check::Prepared>,
    pub reuse: reuse::Turn,
    pub recovery: recovery::Recovery,
    reads: tools::edits::Reads,
}
impl Turn {
    pub(super) fn prepare(
        &mut self,
        opt: &Options,
        db: &Store,
        state: &State,
        round: u64,
        req: &Value,
        replay: bool,
    ) {
        self.prepared = None;
        if round == 0
            && !replay
            && !opt.policy.remote
            && opt.policy.role.is_none()
            && opt.policy.check.as_deref() == Some("python")
            && std::env::var("AMD_AGENT_PREPARE_PYTHON").as_deref() == Ok("1")
            && req["tools"]
                .as_array()
                .is_some_and(|tools| tools.iter().any(|t| t["function"]["name"] == "run_check"))
        {
            self.prepared = check::Prepared::start(&db.obj, &state.tree, &db.staging).ok();
        }
    }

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
        if live::automatic_step() {
            ensure!(
                !opt.policy.remote && calls.iter().all(|c| !c.name.starts_with("mcp__")),
                "external tools are unavailable in automatic live follow-ups"
            );
        }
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
            .map(|c| opt.policy.validate(s, c))
            .collect::<Result<Vec<_>>>()
        {
            Ok(args) => args,
            Err(e) if !s.close_turns => return Err(e),
            Err(_) => {
                let Some(feedback) = self.recovery.invalid(s, &opt.policy, &calls, batch) else {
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
        let parallel = if opt.experiments.overlap
            && !r.serial_only
            && !opt.policy.remote
            && !opt.policy.route.on()
            && !live::stale()
        {
            experiments::overlap(db, s, &calls, &args, &r.generation)?
        } else {
            vec![]
        };
        let mut observed = tools::edits::Reads::new();
        for (i, (c, a)) in calls.iter().zip(args).enumerate() {
            ensure!(!db.cancel.exists(), "cancelled");
            let call_id = format!("{}/{}", r.generation, i);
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
            let dependent = r.serial_only && i > 0 && !calls[..=i].iter().all(independent);
            let denial = if dependent {
                Some(
                    json!({"error":"Wait for previous results before requesting a dependent action","executed":false}),
                )
            } else if matches!(c.name.as_str(), "apply_patch" | "write_file")
                && let Err(e) = workspace::Objects::check_destination(
                    &s.tree,
                    a["path"].as_str().context("missing path")?,
                )
            {
                Some(json!({"error":e.to_string(),"executed":false}))
            } else {
                opt.policy.route.gate(&opt.policy, s, db, c, &a)
            };
            if let Some(out) = denial {
                db.save(
                    s,
                    "tool_gate",
                    json!({"id":c.id,"call_id":call_id,"name":c.name,"output":out}),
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
                    json!({"id":c.id,"call_id":call_id,"name":c.name,"source":out["source"]}),
                    false,
                )?;
                events::tool(db, s, c, Some(&out)).await;
                self.recovery.observe(s, c, &a, &mut out, true)?;
                batch.push(message(&db.obj, &out)?);
                continue;
            }
            s.pending = Some(call_id.clone());
            db.save(
                s,
                "tool_start",
                json!({"name":c.name,"id":c.id,"call_id":call_id,"input_hash":hash(a.to_string())}),
                false,
            )?;
            events::tool(db, s, c, None).await;
            if live::stale() || db.cancel.exists() {
                s.pending = None;
                let out = json!({"error":"Superseded before dispatch","executed":false});
                db.save(
                    s,
                    "tool_cancelled",
                    json!({"id":c.id,"call_id":call_id}),
                    false,
                )?;
                batch.push(message(&db.obj, &out)?);
                continue;
            }
            let head = if c.name == "run_check" {
                db.git_head()
            } else {
                None
            };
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
                outcome(until(budget.work, work).await, true)?
            } else if opt.policy.remote {
                say(json!({"tool":c.name,"args":a,"id":c.id}))?;
                let line = pipe_reply(budget.work).await?;
                let v = wire::parse(line.as_bytes())?;
                ensure!(v["id"] == c.id, "mismatched result");
                v
            } else {
                #[cfg(feature = "probe4")]
                let snapshot = db.probe.take().filter(|snap| {
                    calls.len() == 1 && c.name == "run_check" && snap.current(db, s)
                });
                let work = tools::execute(
                    &db.obj,
                    s,
                    &opt.policy,
                    &self.reads,
                    c,
                    &a,
                    check::Local {
                        staging: &mut db.staging,
                        prepared: self.prepared.take(),
                    },
                );
                #[cfg(feature = "probe4")]
                let work = backend::probe4::observe(
                    snapshot,
                    Some(budget.work.unwrap_or(budget.end)),
                    &db.cancel,
                    work,
                );
                outcome(until(budget.work, work).await, c.name.starts_with("mcp__"))?
            };
            if live::switching() && calls.len() == 1 && s.pending.as_deref() == Some(&call_id) {
                // Execution has finished. Hold its unique receipt across the
                // epoch barrier, never its future or a partial assistant call.
                let pair = [batch[0].clone(), message(&db.obj, &out)?];
                let receipt = handoff::Receipt {
                    call: &call_id,
                    pair: &pair,
                };
                let mut owner = Job {
                    db,
                    s,
                    backend: job.backend,
                    opt,
                };
                live::boundary(&mut owner, Some(receipt)).await;
                ensure!(
                    s.pending.as_deref() == Some(&call_id),
                    "execution receipt already settled"
                );
            }
            if c.name == "run_check" {
                evidence(s, db, &c.id, &mut out, head);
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
            db.save(
                s,
                "tool_end",
                json!({"id":c.id,"call_id":call_id,"output":out}),
                false,
            )?;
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
