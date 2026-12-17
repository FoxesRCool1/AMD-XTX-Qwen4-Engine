use super::*;

pub(super) fn fast(command: &str, task: &str, opts: &Options) -> bool {
    matches!(
        command,
        "status"
            | "diff"
            | "gc"
            | "pick"
            | "tree"
            | "switch"
            | "fork"
            | "recall"
            | "restore"
            | "cancel"
            | "correct"
            | "attach"
            | "pin"
            | "unpin"
            | "apply"
            | "check"
            | "context"
            | "merge"
    ) || (opts.attachments.is_empty()
        && matches!(command, "btw" | "run")
        && !opts.policy.remote
        && !opts.reference
        && history::status_question(task))
}

/// The agent's `--offline` is narrower than the server's: no request and no other program at all.
pub(super) fn offline(root: &Path, direct: bool, opts: &Options) -> Result<()> {
    let reason = if !direct {
        "this command is not a status question"
    } else if root.join(".git").exists() {
        "the current state of a Git workspace needs Git"
    } else if opts.policy.check.is_some() || opts.policy.remote || !opts.attachments.is_empty() {
        "checks, task pipes and attachments start other programs"
    } else {
        return Ok(());
    };
    bail!(
        "agent --offline allows models list or saved status only, and {reason}. No model lookup or download. Leave it out for local \
         inference: the agent connects to 127.0.0.1 only. crimson server --offline is the option \
         that keeps the server on this machine"
    )
}

fn request_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "agent-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// Only allow numeric values across the provider boundary. Never echo
/// session IDs, branch names, task text, model output or arbitrary strings.
pub(super) fn completion(
    s: &session::State,
    config: &Value,
    usage: &Value,
    timings: &Value,
    prior: Option<i64>,
    round: u64,
) {
    let fallback = if s.decision["fallback"] == true {
        Some("shadow_unavailable")
    } else {
        config["decision_fallback"]
            .is_string()
            .then_some("server_defaults")
    };
    eprintln!(
        "{}",
        json!({
            "schema":1,"request_id":request_id(),"route":"agent_completion",
            "reason":if round==0 {"initial_request"} else {"tool_result"},
            "prompt_tokens":usage["prompt_tokens"].as_u64(),
            "generated_tokens":usage["completion_tokens"].as_u64(),
            "reused_tokens":usage["prompt_tokens_details"]["cached_tokens"].as_u64(),
            "queue_ms":timings["queue_ms"].as_f64(),"agent_count":1,
            "reasoning_budget":config["reasoning_budget"].as_u64(),
            "compaction":s.context["last"]["source"].as_i64()!=prior,
            "fallback":fallback
        })
    );
}

pub(super) fn report(direct: bool, data: &Value) {
    let known = direct.then_some(0);
    let valid = data["current"] == true;
    eprintln!(
        "{}",
        json!({
            "schema":1,"request_id":request_id(),
            "route":if direct {"status"} else {"agent"},
            "reason":if !direct {"agent_command"} else if valid {"current_evidence"} else {"unverified"},
            "prompt_tokens":known,"generated_tokens":known,"reused_tokens":known,
            "queue_ms":known,"agent_count":known,"reasoning_budget":known,
            "compaction":direct.then_some(false),
            "fallback":null
        })
    );
}

/// Read-only by default. Synthetic inference requires explicit opt-in.
pub(super) async fn doctor(
    kind: &str,
    backend: &mut Backend,
    opts: &Options,
    probe_json: bool,
    calibrate: bool,
    strict: bool,
) -> Result<()> {
    let config = tokio::time::timeout(Duration::from_secs(5), backend.probe())
        .await
        .context("local model inspection timed out after 5 seconds")?;
    let mut config = match config {
        Ok(v) => v,
        Err(e)
            if matches!(
                inference::Failure::classify(&e),
                Some(inference::Failure::InvalidTemplate | inference::Failure::InvalidOutput)
            ) =>
        {
            return Err(e);
        }
        Err(e) => {
            let failure = inference::Failure::classify(&e).unwrap_or(inference::Failure::Transport);
            let reason = format!(
                "{failure} at {}. Check the local worker and --port. No fallback attempted",
                backend.destination()
            );
            if strict || probe_json || calibrate {
                bail!(reason);
            }
            return summary(kind, opts, Value::Null, Some(reason));
        }
    };
    if probe_json {
        let limit = opts.per_call.min(opts.tokens / 2);
        tokio::time::timeout(Duration::from_secs(opts.seconds), backend.probe_json(limit))
            .await??;
        config["availability"]["inference"] = json!("synthetic JSON probe");
    }
    if calibrate {
        config = tokio::time::timeout(
            Duration::from_secs(opts.seconds),
            backend.calibrate(opts, config),
        )
        .await?
        .map_err(|e| match inference::Failure::classify(&e) {
            Some(kind) => kind.diagnostic(format!("calibration failed: {kind}")),
            None => e,
        })?;
        config["availability"]["inference"] = json!("synthetic calibration");
    }
    config["capabilities"] = backend.capabilities(opts)?;
    config["performance"] = backend.performance(&config, opts)?;
    let config = diagnostic(backend, &config);
    summary(kind, opts, config, None)
}

fn summary(kind: &str, opts: &Options, config: Value, problem: Option<String>) -> Result<()> {
    let mode = if opts.experiments.shadow_enabled() {
        "shadow"
    } else {
        "disabled"
    };
    say(json!({
        "schema":1,"backend":kind,"engine":config,"problem":problem,
        "sandbox_installed":Path::new("/usr/bin/bwrap").exists(),
        "controller":mode,
        "native_build":cfg!(feature="native"),
        "blink_build":cfg!(feature="blink"),
        "h20_demo_build":cfg!(feature="h20-demo")
    }))
}

// Never forward arbitrary model listings, IDs, driver strings, URLs or headers.
// Capabilities and performance are generated here from typed, bounded fields.
fn diagnostic(backend: &Backend, c: &Value) -> Value {
    let report = &c["capabilities"];
    let performance = &c["performance"];
    let samples = report["measurements"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let mut gaps = vec!["task quality", "pin compliance"];
    if performance["resident"].is_null() {
        gaps.push("resident memory");
    }
    if samples.is_empty() {
        gaps.push("latency and throughput (run models calibrate)");
    }
    let decode_ms = samples
        .iter()
        .filter_map(|row| row["decode_tps"].as_f64())
        .rfind(|rate| *rate > 0.0)
        .zip(performance["plan"]["output"].as_u64())
        .map(|(rate, output)| output as f64 * 1000.0 / rate);
    if decode_ms.is_none() {
        gaps.push("decode rate");
    }
    let mut resources = json!({});
    for key in [
        "schema",
        "ram_available",
        "vram_used",
        "device_free",
        "device_keep",
    ] {
        if let Some(n) = c["resources"][key].as_u64() {
            resources[key] = json!(n);
        }
    }
    json!({
        "adapter":backend.adapter_id(),"destination":backend.destination(),
        "render":backend.rendering(),"fingerprint":report["valid_for"],
        "text_only":report["features"]["tools"]["enabled"] != true,
        "worker_epoch":c["worker_epoch"].as_u64(),"seq_ctx":c["seq_ctx"].as_u64(),
        "seqs":c["seqs"].as_u64(),"limits":c["limits"],"availability":c["availability"],
        "resources":resources,"capabilities":report,"performance":performance,
        "cost":{"output_token_ceiling":performance["plan"]["output"],
            "resident_bytes":performance["resident"],
            "decode_ms_at_output_ceiling":decode_ms,
            "observed_wall_ms":samples.iter().filter_map(|row|row["wall_ms"].as_f64()).collect::<Vec<_>>()},
        "measurement_gaps":gaps
    })
}
