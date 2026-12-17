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

/// Build features and the metadata of a reachable engine.
pub(super) async fn doctor(kind: &str, backend: &Backend, opts: &Options) -> Result<()> {
    let config = tokio::time::timeout(Duration::from_secs(5), backend.config())
        .await?
        .unwrap_or(Value::Null);
    let mode = if opts.experiments.shadow_enabled() {
        "shadow"
    } else {
        "disabled"
    };
    println!(
        "{}",
        json!({"schema":1,"backend":kind,"engine":config,"sandbox_installed":Path::new("/usr/bin/bwrap").exists(),"controller":mode,"native_build":cfg!(feature="native"),"blink_build":cfg!(feature="blink")})
    );
    Ok(())
}
