//! Work requests and tool-free closing requests share the same usage ledger.
use super::*;
use closing::until;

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
        let opt = self.opt;
        let limit = req["max_tokens"].as_u64().context("max_tokens")?;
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
            if ids.len() as u64 + limit > config["seq_ctx"].as_u64().unwrap_or_default() {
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
        db.timing.template = admission
            .elapsed()
            .saturating_sub(db.timing.store - prior_store);
        if !closing && round == 0 && opt.experiments.discard_mismatch(&mut req, &ids) {
            db.save(s, "draft_miss", Value::Null, false)?;
        }
        let id = format!("{}-{}-{}", db.id, db.branch, db.head + 1);
        let mut meta = json!({"request_id":id,"branch_id":db.branch,"snapshot_id":fingerprint(&s.tree),"session_id":db.id,"turn_id":s.turn,"prompt":hash(serde_json::to_vec(&ids)?)});
        if s.close_turns {
            meta["closing"] = json!(closing);
            meta["limit"] = json!(limit);
        }
        req["metadata"] = meta.clone();
        checkpoint(&mut req, opt.experiments.checkpoint, &db.branch, closing);
        if let Some(group) = &opt.policy.pair_group {
            req["swarm_pair"] = json!({"group":group,"role":opt.policy.role});
        }
        s.counters.calls += 1;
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
        let result = until(
            deadline,
            self.backend.complete_turn(&req, s.close_turns, admission),
        )
        .await;
        db.timing.stop_waiting(
            result
                .as_ref()
                .and_then(|r| r.as_ref().ok())
                .map_or(&Value::Null, |r| &r.timings),
        );
        let r = match result {
            Some(Ok(reply)) => reply,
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
        };
        let n = r.usage["completion_tokens"].as_u64().unwrap();
        ensure!(
            r.usage["prompt_tokens"]
                .as_u64()
                .is_none_or(|n| n as usize == ids.len()),
            "template or tokenizer changed during generation"
        );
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
        context::observe(s, &r.usage, &r.timings);
        let replay = matches!(self.backend, Backend::Replay(_));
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
        ensure!(n <= limit, "server exceeded limit");
        db.save(s,"reply",json!({"request_id":id,"usage":r.usage,"finish":r.finish,"reasoning_bytes":r.reasoning_bytes,"timings":r.timings,"visible_ms":r.visible_ms}),false)?;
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
