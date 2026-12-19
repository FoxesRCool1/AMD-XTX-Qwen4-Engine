//! Work requests and tool-free closing requests share the same usage ledger.
use super::*;
use closing::until;

#[derive(Debug)]
pub(super) struct Replan;
impl std::fmt::Display for Replan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("live input superseded the prepared turn")
    }
}
impl std::error::Error for Replan {}

impl Job<'_> {
    pub(super) async fn request(
        &mut self,
        mut req: Value,
        config: &Value,
        round: u64,
        deadline: Option<Instant>,
        closing: bool,
    ) -> Result<Option<wire::Reply>> {
        let s = &mut *self.s;
        let db = &mut *self.db;
        #[cfg(feature = "probe4")]
        {
            db.probe = None;
        }
        let opt = self.opt;
        let requested = req["max_tokens"].as_u64().context("max_tokens")?;
        if closing && config.is_null() {
            return Ok(None);
        }
        let mut plan = self
            .backend
            .plan(config, requested, closing || opt.reference)?;
        if config["streaming"] == false {
            req["stream"] = json!(false);
            req.as_object_mut().unwrap().remove("stream_options");
        }
        let mut limit = plan.output;
        if limit != requested {
            req["max_tokens"] = json!(limit);
            opt.configure(&mut req);
        }
        let prior = s.context["last"]["source"].as_i64();
        if closing && db.timing.requested() {
            db.begin_round(round);
        }
        let admission = Instant::now();
        let prior_store = db.timing.store;
        let ids = if closing {
            // A short, self-contained report must not rewrite the conversation.
            let Some(Ok(ids)) = until(deadline, self.backend.tokens(&req)).await else {
                return Ok(None);
            };
            if ids.len() > plan.usable {
                return Ok(None);
            }
            ids
        } else {
            let Some(ids) = until(
                deadline,
                context::fit(db, s, self.backend, &mut req, config, false, opt.reference),
            )
            .await
            else {
                return Ok(None);
            };
            if live::stale() {
                return Err(Replan.into());
            }
            ids?
        };
        if !closing && let Some(skill) = &opt.policy.skill {
            s.context["skill_estimate_within_system"] = json!(skill.len().div_ceil(4));
        }
        if !closing && !opt.policy.loaded.is_empty() && opt.policy.role.is_none() {
            let mut plain = req.clone();
            if let Some(tools) = plain["tools"].as_array_mut() {
                tools.retain(|t| {
                    !t["function"]["name"]
                        .as_str()
                        .is_some_and(|n| n.starts_with("mcp__"))
                });
            }
            let Some(before) = until(deadline, self.backend.tokens(&plain)).await else {
                return Ok(None);
            };
            let before = before?.len();
            s.context["mcp"] = json!({"without":before,"with":ids.len(),"delta":ids.len() as i64-before as i64,"estimated":config["estimated"]==true});
        }
        let schema_delta = if opt.diagnostics
            && !closing
            && req["tools"].as_array().is_some_and(|a| !a.is_empty())
        {
            let mut plain = req.clone();
            plain["tools"] = json!([]);
            let Some(before) = until(deadline, self.backend.tokens(&plain)).await else {
                return Ok(None);
            };
            Some(ids.len() as i64 - before?.len() as i64)
        } else {
            None
        };
        db.timing.template = admission
            .elapsed()
            .saturating_sub(db.timing.store - prior_store);
        if !closing && round == 0 && opt.experiments.discard_mismatch(&mut req, &ids, config) {
            db.save(s, "draft_miss", Value::Null, false)?;
        }
        if !closing && live::stale() {
            return Err(Replan.into());
        }
        let mut retried = false;
        let (mut r, id, start) = loop {
            let id = format!("{}-{}-{}", db.id, db.branch, db.head + 1);
            let mut meta = json!({"request_id":id,"branch_id":db.branch,"snapshot_id":fingerprint(&s.tree),"session_id":db.id,"turn_id":s.turn,"prompt":hash(serde_json::to_vec(&ids)?)});
            if s.close_turns {
                meta["closing"] = json!(closing);
                meta["limit"] = json!(limit);
            }
            req["metadata"] = meta.clone();
            checkpoint(
                &mut req,
                opt.experiments.checkpoint && config["native_checkpoint"] == true,
                &db.branch,
                closing,
            );
            if req["native_checkpoint"] == true && ids.len() < opt.experiments.checkpoint_min {
                req["checkpoint_read_only"] = json!(true);
            }
            if req["native_checkpoint"] == true
                && let Some(ms) = opt.experiments.checkpoint_replay_ms
            {
                // Express the harness policy as a cut in input tokens. Only
                // the worker knows the verified parent on the first request.
                req["checkpoint_interval"] = json!(replay_interval(ms));
            }
            if let Some(group) = &opt.policy.pair_group {
                req["swarm_pair"] = json!({"group":group,"role":opt.policy.role});
            }
            s.counters.calls += 1;
            let binding = config["fingerprint"].as_str().map(str::to_owned);
            if binding != s.binding {
                if closing && s.context.is_object() {
                    s.context["cache"] = Value::Null;
                }
                meta["binding"] = json!(binding);
                s.binding = binding;
            }
            if opt.diagnostics {
                meta["evaluation"] = json!({
                    "adapter":config["adapter"],"profile":config["performance_id"],
                    "model_hash":config["model_id"].as_str().map(hash),
                    "slots":config["seqs"].as_u64(),"window":plan.window,
                    "input":ids.len(),"schema_delta":schema_delta,"estimated":config["estimated"]==true
                });
            }
            let controller = opt.policy.route.on() || !s.decision.is_null();
            if controller {
                meta["controller"] = self.backend.controller_features(
                    config,
                    opt,
                    plan,
                    Some((&req["tools"], ids.len(), schema_delta)),
                )?;
            }
            db.save(s, "request", meta, false)?;
            events::emit(&req["metadata"],"request",||json!({"input":ids.len(),"reserve":s.context["reserve"],"window":config["seq_ctx"],"estimated":config["estimated"],"role":opt.policy.role,"effort":opt.effort,"model":config["model_id"],"workspace":req["metadata"]["snapshot_id"]})).await;
            let admission = (!closing)
                .then(|| live::capture(db.head, &req, config))
                .flatten();
            if admission.is_some() && req["stream"] == true {
                req["h20_admit"] = json!(true);
            }
            db.timing.sent(db.head);
            let start = Instant::now();
            let result = tokio::select! {
                biased;
                _ = live::requested(), if !closing => {
                    db.timing.stop_waiting(&Value::Null);
                    db.save(s, "abandoned", json!({"request_id":id,"reason":"model switch"}),false)?;
                    return Err(Replan.into());
                }
                r = until(deadline, self.backend.complete_turn(&req, s.close_turns, admission)) => r,
            };
            if controller {
                self.backend
                    .observe_attempt(config, matches!(&result, Some(Ok(_))));
            }
            db.timing.stop_waiting(
                result
                    .as_ref()
                    .and_then(|r| r.as_ref().ok())
                    .map_or(&Value::Null, |r| &r.timings),
            );
            match result {
                Some(Ok(reply)) => break (reply, id, start),
                Some(Err(e))
                    if !closing
                        && !retried
                        && config["estimated"] == true
                        && let Some(&inference::RejectedPrompt(actual)) = e.downcast_ref()
                        && actual > ids.len() as u64 =>
                {
                    db.save(
                        s,
                        "abandoned",
                        json!({"request_id":id,"prompt_tokens":actual}),
                        false,
                    )?;
                    self.backend.check_usage(Some(actual), ids.len())?;
                    let remaining = plan
                        .window
                        .saturating_sub(actual)
                        .saturating_sub(plan.internal);
                    ensure!(remaining > 0, Failure::ContextTooLong);
                    let next = self
                        .backend
                        .plan(config, remaining.min(limit), opt.reference)?;
                    next.check(ids.len())?;
                    plan = next;
                    limit = next.output;
                    req["max_tokens"] = json!(limit);
                    opt.configure(&mut req);
                    // No second call if the new output cap changed the input.
                    let Some(recount) = until(deadline, self.backend.tokens(&req)).await else {
                        return Ok(None);
                    };
                    ensure!(recount? == ids, Failure::InvalidTemplate);
                    s.context["plan"] = json!(next);
                    s.context["reserve"] = json!(next.reserve);
                    s.context["free"] = json!(next.usable - ids.len());
                    retried = true;
                }
                Some(Err(e)) if !closing => return Err(e),
                _ => {
                    db.save(
                        s,
                        "abandoned",
                        json!({"request_id":id,"timeout":result.is_none()}),
                        false,
                    )?;
                    return Ok(None);
                }
            }
        };
        let n = r.usage["completion_tokens"].as_u64().unwrap();
        self.backend
            .check_usage(r.usage["prompt_tokens"].as_u64(), ids.len())?;
        ensure!(n <= limit, "server exceeded limit");
        if let Some(actual) = r.usage["prompt_tokens"].as_u64()
            && !self.backend.is_replay()
        {
            ensure!(
                actual <= plan.window - plan.internal - n
                    && config["limits"]["max_input_tokens"]
                        .as_u64()
                        .is_none_or(|cap| actual <= cap),
                Failure::ContextTooLong
            );
        }
        let cached = r.usage["prompt_tokens_details"]["cached_tokens"]
            .as_u64()
            .unwrap_or_default();
        ensure!(
            !opt.policy.remote || round > 0 || cached == 0,
            "foreign prefix"
        );
        if opt.diagnostics {
            controls::completion(s, config, &r.usage, &r.timings, prior, round);
        }
        s.counters.cached += cached;
        if let Some(ms) = opt.experiments.checkpoint_replay_ms
            && let Some(n) = r.timings["native_checkpoint"]["pending_tokens"].as_u64()
        {
            let report = &mut r.timings["native_checkpoint"];
            report["estimated_ms"] = json!(replay_us(n) as f64 / 1000.);
            report["threshold_ms"] = json!(ms);
        }
        context::observe(s, &r.usage, &r.timings);
        let replay = self.backend.is_replay();
        if !replay {
            self.backend
                .observe(config, &r, start.elapsed(), opt.policy.pair_group.is_some());
        }
        let metrics = || {
            if replay {
                replay::metrics(&r)
            } else {
                events::metrics(&r, start.elapsed().as_secs_f64())
            }
        };
        if !closing {
            s.context["occupied"] = r.usage["total_tokens"].clone();
            s.context["output_reserve"] = json!(limit);
            s.context["last_completion"] = metrics();
        }
        s.context["cached"] = json!(cached);
        s.context["image_tokens"] = json!(
            r.usage["prompt_tokens_details"]["image_tokens"]
                .as_u64()
                .unwrap_or_default()
        );
        s.counters.prefill += r.usage["prompt_tokens"]
            .as_u64()
            .unwrap_or_default()
            .saturating_sub(cached);
        s.counters.generated += n;
        s.counters.pair_rounds += r.timings["pair_rounds"].as_u64().unwrap_or_default();
        s.counters.sibling_rounds += r.timings["sibling_rounds"].as_u64().unwrap_or_default();
        db.save(s,"reply",json!({"request_id":id,"usage":r.usage,"finish":r.finish,"reasoning_bytes":r.reasoning_bytes,"timings":r.timings,"visible_ms":r.visible_ms,"tool_ms":r.tool_ms}),false)?;
        if !closing {
            #[cfg(feature = "probe4")]
            if r.calls.len() == 1
                && r.calls.values().all(|c| c.name == "run_check")
                && !opt.policy.remote
                && !live::stale()
            {
                db.probe = self.backend.capture_probe(&req, deadline);
            }
            db.side_header = live::side::Header::capture(db.head, &req, config);
        }
        events::emit(&req["metadata"], "usage", metrics).await;
        Ok(Some(r))
    }
}

// The closing report has its own prompt. Saving it would replace the
// conversation prefix in the session's single native checkpoint.
fn checkpoint(req: &mut Value, enabled: bool, branch: &str, closing: bool) {
    if enabled && branch == "main" && !closing {
        req["native_checkpoint"] = json!(true);
    }
}

#[test]
fn only_main_work_requests_can_replace_a_checkpoint() {
    for (enabled, branch, closing, expected) in [
        (true, "main", false, true),
        (true, "main", true, false),
        (true, "fork", false, false),
        (false, "main", false, false),
    ] {
        let mut req = json!({});
        checkpoint(&mut req, enabled, branch, closing);
        assert_eq!(req.get("native_checkpoint").is_some(), expected);
    }
}

// RX 7900 XTX, Q8 at 500k, including the first short batch.
const FIXED_US: u64 = 100_000;
const TOKEN_US: u64 = 260;
fn replay_us(tokens: u64) -> u64 {
    if tokens == 0 {
        0
    } else {
        FIXED_US.saturating_add(tokens.saturating_mul(TOKEN_US))
    }
}

fn replay_interval(ms: u32) -> u64 {
    (u64::from(ms) * 1000)
        .saturating_sub(FIXED_US)
        .div_ceil(TOKEN_US)
        .max(1)
}

#[test]
fn first_suffix_at_or_over_target() {
    for ms in [1, 100, 101, 635, 1000, u32::MAX] {
        let n = replay_interval(ms);
        assert!(replay_us(n - 1) < u64::from(ms) * 1000);
        assert!(replay_us(n) >= u64::from(ms) * 1000);
    }
}
