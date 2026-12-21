//! Publish resolved values from the same configuration used by the worker.
use super::*;

pub(super) struct Resolved {
    pub n: usize,
    pub ctx_class: u32,
    pub resident: u64,
    pub effective: usize,
    pub mtp: model::verify::MtpRevision,
}

impl Resolved {
    pub fn configure(
        self,
        flags: &Flags<'_>,
        addr: &str,
        w: &model::Weights,
        opt: &engine_worker::Options,
        app: &mut App,
    ) -> bool {
        let Self {
            n,
            ctx_class,
            resident,
            effective,
            mtp,
        } = self;
        let flag = |k: &str| flags.flag(k);
        let arg = |k: &str| flags.arg(k);
        let exe = std::env::current_exe().ok();

        app.set_slot_capacity(opt.seqs);
        app.config = serde_json::json!({
            "profile": w.layout.name(),
            "capabilities":{"schema":1,"internal_positions":0,"tools":true,"parallel_calls":true,
                "streaming":true,"json_object":true,"native_qwen4":true},
            "offline":flag("--offline"),
            "diagnostics":flag("--diagnostics"),
            "model_source":model::model_source(arg("--model").is_some()),
            "mtp_active":opt.depth.drafts()>0,
            "ngram": profile::ngram(w, flag("--hash-weights")),
            "sampling": profile::sampling(app),
            "mmproj": opt.vision.as_ref().map(|_| true),
            "image_tokens": app.vision.as_ref().map(|v| [v.min_tokens, v.max_tokens, v.cap]),
            "image_strict_max": app.vision.as_ref().map(|v| v.strict_max),
            "mtp_block": if n==0 {"disabled"} else {mtp.name()},
            "reasoning_budget": app.reasoning_budget,
            "no_tools_note": app.no_tools_note,
            "kv": if opt.kv_q8 { "q8_0" } else { "f16" },
            "seqs": opt.seqs,
            "h20_side": opt.side_enabled(),
            "host_expert_layers": opt.host_expert_layers,
            "ctx": ctx_class,
            "kv_hot": opt.hot,
            "spec_depth": opt.depth.drafts(),
            "margins": opt.depth.margins(),
            "suffix": opt.suffix.map(|p| p.min_k),
            "call_margins": opt.suffix.and_then(|p| p.call_depth).and_then(|d| d.margins()),
            "shortlist": effective,
            "prefill_chunk_tokens": if gpu::window_prefill() { None } else { engine::decode::Decoder::prefill_chunk() },
            "prefill_format": if gpu::window_prefill() { "windows" } else { engine::decode::prefill_format().name() },
            "prefill_scratch_bytes": null,
            "prefill_dense_correction": std::env::var("PF_DENSE_CORRECTION").as_deref().unwrap_or("both"),
            "prefill_expert_correction": std::env::var("PF_EXPERT_CORRECTION").as_deref().unwrap_or("both"),
            "park": opt.park,
            "park_budget_bytes": opt.park_budget,
            "host_cache_budget_bytes": opt.host_cache_budget,
            "resident_host_kv_bytes": resident,
            "checkpoint_capacity_bytes": engine::decode::checkpoint_capacity(opt.seqs),
            "idle_unload_s": opt.idle.map(|d| d.as_secs()),
            "round_log": opt.round_log.as_ref().map(|_| true),
            "test_token_log": opt.token_log.as_ref().map(|_| true),
            "binary": exe.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy()),
            "binary_mtime": exe
                .and_then(|p| std::fs::metadata(p).ok()?.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs()),
        });
        opt.describe_sequences(&mut app.config);
        app.config["test_schedule"] = serde_json::json!(opt.test_schedule);
        app.config["prefill_batch_tokens"] = serde_json::Value::Null;
        if ctx_class > 262144 {
            app.config["experimental_context"] = serde_json::json!(true);
            app.config["trained_context"] = serde_json::json!(w.cfg.context_train);
            app.config["capacity_test"] = serde_json::json!(ctx_class > 524288);
        }
        if opt.auto_solo {
            app.config["solo_policy"] = serde_json::json!("auto");
        }
        if std::env::var("CRIMSON_DRAFT_BRIDGE").as_deref() == Ok("1") {
            app.config["draft_bridge"] = serde_json::json!(n > 0 && opt.suffix.is_some());
        }
        if std::env::var("CRIMSON_ADAPTIVE_MTP").as_deref() == Ok("1") {
            app.config["adaptive_mtp"] =
                serde_json::json!(n > 1 && opt.suffix.is_some_and(|p| p.marks.is_some()));
        }
        app.config["isolated_swarm"] = serde_json::json!(opt.seqs == 2);
        app.config["identity"] =
            profile::identity(w, app, arg("--mmproj").as_deref(), flag("--hash-weights"));
        opt.placement.describe_config(&mut app.config);
        profile::swarm(&mut app.config, addr).unwrap_or_else(|e| die(e));
        profile::controller(app, &w.model).unwrap_or_else(|e| die(e));
        if flag("--print-config") {
            let config = &mut app.config;
            config["sources"] = settings::sources(flag, n);
            // Report the listener policy without printing a host name or LAN address.
            let socket = addr.parse::<std::net::SocketAddr>().ok();
            config["listener"] = serde_json::json!({
                "numeric_loopback": socket.is_some_and(|s| s.ip().is_loopback()),
                "port": socket.map(|s| s.port())
            });
            config["build_features"] = serde_json::json!({
                "decision":cfg!(feature="decision"),
                "blink":cfg!(feature="blink"),
                "transfer_profile":cfg!(feature="transfer-profile")
            });
            config["model"] = serde_json::json!(w.model.files[0].path);
            config["ctx"] = serde_json::json!(ctx_class);
            config["alias"] = serde_json::json!(app.model_id);
            println!("{}", serde_json::to_string_pretty(&config).unwrap());
            return false;
        }
        true
    }
}
