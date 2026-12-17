//! Versioned local observations for advisory controllers. Unknown numbers
//! stay absent. Only the matching performance series can supply rates.
use super::*;

fn measurements(rows: &Value, key: &Value) -> Value {
    let series = rows
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| key.is_string() && r["profile"] == *key);
    let mut attempts = 0u32;
    let mut failures = 0u32;
    let mut last = &Value::Null;
    let mut tool_ms = None;
    for row in series {
        if let Some(ok) = row["request_ok"].as_bool() {
            attempts += 1;
            failures += u32::from(!ok);
        }
        if row["generated"].is_u64() && row["synthetic"] != true {
            last = row;
        }
        if let Some(ms) = row["tool_result_ms"].as_f64() {
            tool_ms = Some(ms);
        }
    }
    let rate = |name: &str| last[name].as_f64().filter(|v| v.is_finite() && *v > 0.);
    json!({"profile":key, "attempts":attempts, "failures":failures,
        "failure_rate":(attempts>0).then(||f64::from(failures)/f64::from(attempts)),
        "prefill_tps":rate("prefill_tps"),"decode_tps":rate("decode_tps"),
        "ttft_ms":last["ttft_ms"],"tool_result_ms":tool_ms,"parallel":last["parallel"]})
}

impl Backend {
    pub(crate) fn controller_features(
        &self,
        c: &Value,
        opts: &Options,
        plan: budget::Plan,
        rendered: Option<(&Value, usize, Option<i64>)>,
    ) -> Result<Value> {
        let report = self.capabilities(opts)?;
        ensure!(
            c["fingerprint"].is_null() || c["fingerprint"] == report["valid_for"],
            Failure::InvalidTemplate
        );
        let features = &report["features"];
        let mut enabled = json!({});
        for name in [
            "tools",
            "tool_results",
            "edit",
            "run_check",
            "parallel_calls",
            "streaming",
            "images",
            "checkpoint",
            "fork",
            "batching",
            "draft_prefill",
            "json_object",
        ] {
            enabled[name] = features[name]["enabled"].clone();
        }
        if enabled["streaming"] != true || !live::enabled() {
            enabled["fork"] = json!(false);
        }
        if !opts.experiments.draft_prefill {
            enabled["draft_prefill"] = json!(false);
        }
        let schema=rendered.map(|(tools,_,tokens)|{
            let list=tools.as_array().map_or(&[][..], Vec::as_slice);
            let properties:usize=list.iter().filter_map(|t|t["function"]["parameters"]["properties"].as_object())
                .map(|p|p.len()).sum();
            json!({"count":list.len(),"properties":properties,"bytes":tools.to_string().len(),"token_delta":tokens})
        });
        let input = rendered.map(|(_, n, _)| n);
        Ok(
            json!({"version":2,"binding":report["valid_for"],"adapter":c["adapter"],
            "effective":enabled,"slots":c["seqs"].as_u64(),"estimated":c["estimated"]==true,
            "input_limit":plan.usable,"reserve":plan.reserve,"input":input,
            "free":input.and_then(|n|plan.usable.checked_sub(n)),"schemas":schema,
            "cost":measurements(&report["measurements"],&c["performance_id"]),
            "quality":{"tool_selection":null,"review":null,"delegation":null,
                       "compaction":null,"speculation":null}}),
        )
    }

    pub(crate) fn observe_attempt(&self, c: &Value, ok: bool) {
        if let Ok(p) = self.adapter.profile()
            && !self.is_replay()
            && c["fingerprint"] == p.fingerprint
        {
            p.performance
                .push(json!({"profile":c["performance_id"],"request_ok":ok}));
        }
    }
}

#[tokio::test]
async fn ma09_costs_are_local_unknowns_stay_null_and_reload_resets_evidence() -> Result<()> {
    let b = Backend::http(1);
    let mut m = json!({"id":"fixture","meta":{"chat_protocol":"amd-engine-chat-v1",
        "engine":{"seq_ctx":4096,"seqs":1,"h20_side":true}}});
    let c = b.adapter.inspect(&b.transport, m.clone()).await?;
    let mut opt = crate::invocation::defaults();
    opt.stream = false;
    let get = |c: &Value| {
        b.controller_features(
            c,
            &opt,
            b.plan(c, 64, false)?,
            Some((&json!([]), 100, None)),
        )
    };
    let before = get(&c)?;
    assert_eq!(before["version"], 2);
    assert_eq!(before["effective"]["fork"], false);
    assert_eq!(before["effective"]["edit"], false);
    assert_eq!(
        before["free"],
        before["input_limit"].as_u64().unwrap() - 100
    );
    assert!(before["cost"]["failure_rate"].is_null());
    b.observe_attempt(&c, false);
    b.observe_attempt(&c, true);
    let p = b.adapter.profile()?;
    p.performance
        .push(json!({"profile":c["performance_id"],"generated":1,
        "prefill_tps":0,"decode_tps":4.5,"parallel":2}));
    p.performance
        .push(json!({"profile":"other","generated":1,"prefill_tps":77,"decode_tps":88}));
    let current = get(&c)?;
    assert_eq!(current["cost"]["failure_rate"], 0.5);
    assert_eq!(current["cost"]["decode_tps"], 4.5);
    assert!(current["cost"]["prefill_tps"].is_null());
    assert_eq!(current["cost"]["parallel"], 2);
    assert!(current["quality"]["tool_selection"].is_null());
    m["meta"]["engine"]["worker_epoch"] = json!(2);
    let next = b.adapter.inspect(&b.transport, m).await?;
    assert!(get(&next)?["cost"]["decode_tps"].is_null());
    assert!(get(&next)?["cost"]["failure_rate"].is_null());
    Ok(())
}
