//! Stable protocol capabilities and request-level compatibility checks.

use super::*;

/// Validate behavioural requirements before projecting either wire format.
pub(super) fn check_features(req: &Value) -> Result<(), ApiError> {
    json_mode::check(req)?;
    if !req["chat_template_kwargs"].is_null() && !req["chat_template_kwargs"].is_object() {
        return Err(ApiError::bad("chat_template_kwargs must be an object"));
    }
    if !req["tools"].is_null() && !req["tools"].is_array() {
        return Err(ApiError::bad("tools must be an array"));
    }
    for (name, enabled) in [
        ("logprobs", req["logprobs"] != false),
        ("top_logprobs", req["top_logprobs"] != 0),
        (
            "logit_bias",
            !req["logit_bias"]
                .as_object()
                .is_some_and(|bias| bias.is_empty()),
        ),
    ] {
        if enabled && !req[name].is_null() {
            return Err(ApiError::bad(format!("{name} is not supported")));
        }
    }
    Ok(())
}

pub(super) async fn models(State(app): State<Arc<App>>) -> Json<Value> {
    // Listing models must not commit a lazy server to a chunk before it sees the GPU.
    let mut config = app.config.clone();
    // Protocol support is stable across reloads. Capacity lives in n_ctx,
    // model-specific options in the profile and readiness in /health.
    let caps = &mut config["capabilities"];
    for name in [
        "single_tool_call",
        "thinking",
        "prompt_progress",
        "reasoning_usage",
        "cache_usage",
        "context_details",
        "stop_sequence",
        "request_id",
    ] {
        caps[name] = json!(true);
    }
    for name in [
        "strict_json_schema",
        "strict_tools",
        "logprobs",
        "top_logprobs",
        "logit_bias",
        "cancel_by_id",
    ] {
        caps[name] = json!(false);
    }
    config["worker_epoch"] = json!(app.worker_epoch.load(Ordering::Acquire));
    if app.loaded.load(Ordering::Acquire)
        && let Some(resources) = app.resources.lock().unwrap().as_ref()
    {
        config["resources"] = resources.snapshot();
        if config["solo_policy"] == "auto"
            && config["resources"]["solo_verify_columns"] == engine::decode::MAX_VERIFY_COLS
        {
            let depth = engine::spec::Depth::XTX_SOLO;
            config["spec_depth"] = json!(depth.drafts());
            config["margins"] = json!(depth.margins());
            config["draft_bridge"] = json!(true);
            config["full_two"] = json!("wide");
            config["copy_policy"] = json!("long");
        }
    }
    if let Some(slot) = &app.placement
        && app.loaded.load(Ordering::Acquire)
    {
        let plan = slot.lock().unwrap().clone();
        config["host_expert_layers"] = json!(plan["layers"].as_array().map(Vec::len));
        config["host_cache_budget_bytes"] = plan["buffers"]["cache_target"].clone();
        config["park_budget_bytes"] = plan["buffers"]["park_target"].clone();
        if config["park_budget_bytes"] == 0 {
            config["park"] = json!(0);
        }
        config["kv_hot"] = plan["hot"].clone();
        config["placement"] = plan;
    }
    prefill_layout(&app, &mut config);
    Json(json!({
        "object": "list",
        "data": [{
            "id": app.model_id,
            "object": "model",
            "created": app.started,
            "owned_by": "amd-engine",
            "meta": {"instance_id":app.instance_id,"n_ctx": app.ctx, "n_vocab": app.tok.tokens.len(), "engine": config},
        }],
    }))
}
