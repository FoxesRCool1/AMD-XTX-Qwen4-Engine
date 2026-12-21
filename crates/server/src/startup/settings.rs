use serde_json::{Value, json};

pub(super) fn margins(flag: &str, text: &str, depth: usize) -> Result<Vec<f32>, String> {
    let values = text
        .split(',')
        .map(str::parse::<f32>)
        .collect::<Result<Vec<_>, _>>();
    match values {
        Ok(v) if matches!(depth, 2 | 3) && v.len() == depth && v.iter().all(|x| x.is_finite()) => {
            Ok(v)
        }
        _ => Err(format!(
            "{flag} {text}: expected finite comma-separated values at depth 2 or 3, one per draft (depth {depth})"
        )),
    }
}

// Treat a manually configured speculation profile as a unit. In particular
// --margins A,B without --spec still selects the original two-draft policy.
pub(super) fn auto_solo(flag: impl Fn(&str) -> bool, env: impl Fn(&str) -> bool) -> bool {
    ![
        "--spec",
        "--margins",
        "--no-margins",
        "--call-margins",
        "--no-call-margins",
        "--suffix",
        "--no-suffix",
        "--shortlist",
    ]
    .into_iter()
    .any(flag)
        && ![
            "CRIMSON_W12",
            "CRIMSON_DRAFT_BRIDGE",
            "CRIMSON_FULL_TWO",
            "CRIMSON_COPY_POLICY",
            "CRIMSON_ADAPTIVE_MTP",
        ]
        .into_iter()
        .any(env)
}

// Report only known sources. Never dump environment values or paths.
pub(super) fn sources(flag: impl Fn(&str) -> bool, depth: usize) -> Value {
    let source = |options: &[&'static str], default: &'static str| {
        options
            .iter()
            .copied()
            .find(|k| {
                if k.starts_with("--") {
                    flag(k)
                } else {
                    std::env::var(k).is_ok()
                }
            })
            .unwrap_or(default)
    };
    let windows = gpu::window_prefill();
    json!({
        "sampling":{
            "temperature":source(&["--temp"],"preset by mode"),
            "top_k":source(&["--top-k"],"preset by mode"),
            "top_p":source(&["--top-p"],"preset by mode"),
            "presence_penalty":source(&["--presence-penalty"],"preset by mode")
        },
        "reasoning_budget":source(&["--reasoning-budget"],"default"),
        "ctx":source(&["--ctx"],"default"),
        "seqs":source(&["--seqs"],"default"),
        "h20_side":source(&["AMD_H20_SIDE"],"default"),
        "swarm":source(&["AMD_SWARM"],"default"),
        "decision_mode":source(&["AMD_DECISION"],"default"),
        "seq_ctx":"derived from ctx and seqs",
        "total_ctx":"seq_ctx times seqs",
        "max_decode_width":"derived from seqs",
        "experimental_seqs":source(&["--experimental-seqs"],"default"),
        "kv":source(&["--kv"],"auto by ctx"),
        "kv_hot":source(&["--kv-hot","KV_HOT"],"auto"),
        "spec_depth":source(&["--spec"],"default"),
        "margins":source(&["--margins","--no-margins","--spec"],"default"),
        "suffix":if depth==0 {"--spec"}else{source(&["--suffix","--no-suffix"],"auto")},
        "call_margins":if depth==0 {"--spec"}else{source(&["--call-margins","--no-call-margins","--suffix","--no-suffix"],"default")},
        "shortlist":source(&["--shortlist"],"default"),
        "prefill_format":if windows {"AMD_ENGINE_NO_WMMA"}else{source(&["--prefill","PF_F16"],"default")},
        "prefill_chunk_tokens":if windows {"AMD_ENGINE_NO_WMMA"}else{source(&["PF_MAX_TOK"],"auto at load")},
        "prefill_batch_tokens":if windows {"AMD_ENGINE_NO_WMMA"}else{source(&["PF_BATCH_TOK","PF_XTX_PREFILL"],"auto on compatible XTX")},
        "prefill_dense_correction":source(&["PF_DENSE_CORRECTION"],"default"),
        "prefill_expert_correction":source(&["PF_EXPERT_CORRECTION"],"default"),
        "park":source(&["--park"],"default"),
        "park_budget_bytes":source(&["--park-budget"],"default"),
        "host_cache_budget_bytes":source(&["--host-cache-budget"],"default"),
        "idle_unload_s":source(&["--idle-unload"],"default")
    })
}

#[test]
fn explicit_margins_match_depth_exactly() {
    for s in ["1,x,2", "1,,2", "NaN,2", "1,inf", "1,2,3", "1,"] {
        assert!(margins("--margins", s, 2).is_err());
    }
    assert!(margins("--margins", "1", 1).is_err());
    assert_eq!(
        margins("--call-margins", "0.5,1,2", 3).unwrap(),
        [0.5, 1., 2.]
    );
}

pub(super) fn conflicts(flag: impl Fn(&str) -> bool) {
    for (on, off) in [
        ("--margins", "--no-margins"),
        ("--call-margins", "--no-call-margins"),
        ("--suffix", "--no-suffix"),
    ] {
        if flag(on) && flag(off) {
            super::die(format!("{on} conflicts with {off}"))
        }
    }
}

#[test]
fn explicit_speculation_controls_keep_their_own_profile() {
    assert!(auto_solo(
        |k| matches!(k, "--ctx" | "--kv" | "--temp" | "--preload"),
        |_| false
    ));
    for pin in [
        "--spec",
        "--margins",
        "--no-margins",
        "--call-margins",
        "--no-call-margins",
        "--suffix",
        "--no-suffix",
        "--shortlist",
    ] {
        assert!(!auto_solo(|k| k == pin, |_| false), "{pin}");
    }
    for key in [
        "CRIMSON_W12",
        "CRIMSON_DRAFT_BRIDGE",
        "CRIMSON_FULL_TWO",
        "CRIMSON_COPY_POLICY",
        "CRIMSON_ADAPTIVE_MTP",
    ] {
        assert!(!auto_solo(|_| false, |k| k == key), "{key}");
    }
}
