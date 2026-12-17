use crate::{args, profile};

use crate::api::{App, router};
use crate::engine_worker;
use std::sync::{Arc, atomic::AtomicBool};

pub fn die(msg: String) -> ! {
    eprintln!("amd-engine-server: {msg}");
    std::process::exit(2)
}

/// Shared CLI bootstrap. As in the standalone server, invalid options
/// terminate the command. No listener is created here.
pub fn start(a: Vec<String>) -> Option<(String, axum::Router, std::thread::JoinHandle<()>)> {
    start_native(a, None)
}

/// The optional directory comes from the leased local session, never a request.
pub fn start_native(
    a: Vec<String>,
    checkpoint: Option<(std::path::PathBuf, std::fs::File)>,
) -> Option<(String, axum::Router, std::thread::JoinHandle<()>)> {
    start_interruptible(a, checkpoint, Arc::default())
}

pub fn start_interruptible(
    a: Vec<String>,
    checkpoint: Option<(std::path::PathBuf, std::fs::File)>,
    shutdown: Arc<AtomicBool>,
) -> Option<(String, axum::Router, std::thread::JoinHandle<()>)> {
    match args::check(&a).unwrap_or_else(|e| die(e)) {
        args::Early::Help => {
            print!("{}", args::USAGE);
            return None;
        }
        args::Early::Version => {
            println!("amd-engine-server {}", env!("ENGINE_VERSION"));
            return None;
        }
        args::Early::ListDevices => {
            let all = gpu::devices().unwrap_or_else(|e| die(e.to_string()));
            all.iter().for_each(|d| println!("{d}"));
            return None;
        }
        args::Early::Serve => {}
    }
    args::check_prefill_chunk().unwrap_or_else(|e| die(e));
    let arg = |k: &str| {
        args::options(&a)
            .find(|(key, _)| *key == k)?
            .1
            .map(String::from)
    };
    let flag = |k: &str| args::options(&a).any(|(key, _)| key == k);
    let parsed = |k: &str, d: &str| arg(k).unwrap_or_else(|| d.to_string());
    let addr = args::address(&parsed("--host", "127.0.0.1"), &parsed("--port", "8090"));
    if flag("--offline")
        && !addr
            .parse::<std::net::SocketAddr>()
            .is_ok_and(|a| a.ip().is_loopback())
    {
        die("--offline requires a numeric loopback listener".into());
    }
    let (w, mut opt, mtp) = profile::select(
        arg("--model"),
        arg("--ngram"),
        arg("--spec").and_then(|v| v.parse::<usize>().ok()) != Some(0),
    )
    .unwrap_or_else(|e| die(e));
    if let Some(d) = arg("--device") {
        gpu::select_device(&d);
    }
    engine_worker::placement::configure(&mut opt, arg, flag).unwrap_or_else(|e| die(e));
    if let Some(value) = arg("--ctx") {
        opt.ctx = value
            .parse()
            .ok()
            .filter(|n| matches!(n, 16384 | 32768 | 65536 | 98304 | 131072 | 262144))
            .unwrap_or_else(|| {
                die(format!(
                    "--ctx {value}: 16384, 32768, 65536, 98304, 131072 or 262144"
                ))
            });
    }
    let kv = arg("--kv");
    opt.kv_q8 = args::kv_format(opt.ctx, kv.as_deref()).unwrap_or_else(|e| die(e));
    // TODO MA2: resident sequences share the card memory of one context
    if let Some(value) = arg("--seqs") {
        opt.seqs = value
            .parse()
            .ok()
            .filter(|n| matches!(n, 1 | 2))
            .unwrap_or_else(|| die(format!("--seqs {value}: 1 or 2")));
    }
    let ctx_class = opt.ctx;
    args::check_ring(ctx_class, opt.kv_q8, flag("--kv-hot")).unwrap_or_else(|e| die(e));
    if let Some(value) = arg("--kv-hot") {
        if std::env::var_os("KV_HOT").is_some() {
            die("use either --kv-hot or KV_HOT".into());
        }
        opt.hot = args::kv_hot(ctx_class, &value).unwrap_or_else(|e| die(e));
    } else {
        (opt.ctx, opt.hot) = engine::decode::seq_room(ctx_class, opt.kv_q8, opt.seqs);
    }
    eprintln!(
        "amd-engine-server: --ctx {ctx_class}, KV {} ({}), {} sequence(s), {} tokens each, {} on GPU per sequence",
        if opt.kv_q8 { "q8" } else { "f16" },
        if kv.is_some() { "explicit" } else { "auto" },
        opt.seqs,
        opt.ctx,
        opt.hot
    );
    let n = arg("--spec").map_or(opt.depth.drafts(), |value| {
        value
            .parse()
            .ok()
            .filter(|&d| d <= 3)
            .unwrap_or_else(|| die("--spec: 0 to 3".into()))
    });
    // margins: two gate depth 2 (default 0.5,1), three gate depth 3 (TODO S2); a count that does not
    // match the depth is ignored
    let mut margins = opt.depth.margins();
    if flag("--no-margins") {
        margins = None;
    } else if let Some(m) = arg("--margins") {
        let v: Vec<f32> = m.split(',').filter_map(|x| x.parse().ok()).collect();
        if !(2..=3).contains(&v.len()) {
            die(format!("--margins {m}: two or three numbers, e.g. 0.5,1"));
        }
        margins = Some(v);
    }
    opt.depth = engine::spec::Depth::from_parts(n, margins.as_deref());
    // Resolve the automatic suffix policy once the tokenizer is ready.
    let suffix_arg = if flag("--no-suffix") {
        None
    } else {
        Some(arg("--suffix").unwrap_or_else(|| "auto".into()))
    };
    if let Some(k) = suffix_arg.as_deref().filter(|&k| k != "auto") {
        let k = k
            .parse()
            .ok()
            .filter(|&k| k >= engine::spec::suffix::KMIN)
            .unwrap_or_else(|| {
                die(format!(
                    "--suffix {k}: auto or a match length of at least 3"
                ))
            });
        opt.suffix = Some(engine::spec::suffix::SuffixPolicy::uniform(k));
    }
    let shortlist = parsed("--shortlist", &opt.shortlist.to_string());
    opt.shortlist =
        engine::spec::parse_shortlist(&shortlist, opt.depth.drafts()).unwrap_or_else(|e| die(e));
    opt.idle = args::wait_seconds("--idle-unload", arg("--idle-unload")).unwrap_or_else(|e| die(e));
    if let Some(n) = arg("--park") {
        opt.park = n
            .parse()
            .ok()
            .filter(|n| *n <= 64)
            .unwrap_or_else(|| die("--park: a number from 0 to 64".into()));
    }
    if let Some(gib) = arg("--park-budget") {
        opt.park_budget = gib
            .parse::<u64>()
            .ok()
            .filter(|g| (1..=1024).contains(g))
            .unwrap_or_else(|| die("--park-budget: GiB, 1 to 1024".into()))
            << 30;
    }
    let resident = engine::decode::resident_host_bytes(opt.ctx, opt.hot, opt.kv_q8, opt.seqs);
    opt.host_cache_budget = arg("--host-cache-budget")
        .map(|gib| args::host_cache_budget(&gib, resident).unwrap_or_else(|e| die(e)));
    opt.preload = flag("--preload");
    opt.shutdown = shutdown;
    opt.round_log = arg("--round-log").map(std::path::PathBuf::from);
    let prefill = arg("--prefill")
        .or_else(|| std::env::var("PF_F16").ok())
        .unwrap_or_else(|| "f16".into());
    engine::decode::set_prefill_format(
        engine::decode::PrefillFormat::parse(&prefill)
            .unwrap_or_else(|| die(format!("--prefill {prefill}: f16, dense or split"))),
    );
    // image input (TODO V7): the tower's file, and the tokens per image (the llama.cpp route's setting)
    let tokens = |flag: &str| -> u32 {
        parsed(flag, "1024")
            .parse()
            .ok()
            .filter(|n| (vision::MIN_TOKENS..=vision::MAX_TOKENS).contains(n))
            .unwrap_or_else(|| die(format!("{flag}: a number from 8 to 4096")))
    };
    let (image_min, image_max) = (tokens("--image-min-tokens"), tokens("--image-max-tokens"));
    let image_strict_max = flag("--image-strict-max");
    if image_min > image_max {
        die("--image-min-tokens is above --image-max-tokens".into());
    }
    // The tower is built for the largest image whose scratch fits the prefill scratch it borrows: more
    // than --image-max-tokens, which an upscaled image can pass (see `VisionApi::cap`).
    let mut image_cap = 0;
    opt.vision = arg("--mmproj").map(|p| {
        if gpu::window_prefill() {
            die("AMD_ENGINE_NO_WMMA=1 supports text only".to_string())
        }
        let m = model::gguf::Model::open(&p).unwrap_or_else(|e| die(e.to_string()));
        let cfg = vision::Config::from_gguf(&m).unwrap_or_else(|e| die(e.to_string()));
        // Validate against the smaller guaranteed plan before the GPU is opened.
        let chunk = engine::decode::Decoder::prefill_chunk().unwrap_or(1024);
        let room = engine::decode::Decoder::prefill_plan(opt.ctx, chunk).bytes();
        let fits = |t: u32| engine::vit::work_bytes(&m, &cfg, t, engine::vit::Home::Stream) <= room;
        image_cap = (1..=vision::MAX_TOKENS / 64).rev().map(|k| 64 * k).find(|&t| fits(t)).unwrap_or(0);
        if image_cap < image_max {
            die(format!(
                "--image-max-tokens {image_max}: the prefill scratch ({} MiB) has room for images of {image_cap} tokens",
                room >> 20
            ));
        }
        crate::tower::VisionOptions {
            mmproj: p.into(),
            max_tokens: image_cap,
            reserve: parsed("--vision-reserve", "256")
                .parse::<u64>()
                .ok()
                .filter(|&mib| mib <= 1 << 20)
                .unwrap_or_else(|| die("--vision-reserve: MiB".into()))
                << 20,
        }
    });
    let (tx, rx) = std::sync::mpsc::channel();
    let loaded = Arc::new(AtomicBool::new(false));
    let mut app =
        App::new(&w.model, opt.ctx as usize, tx, loaded.clone()).unwrap_or_else(|e| die(e));
    if suffix_arg.as_deref() == Some("auto") {
        let id = |s: &str| {
            app.tok
                .token_id(s)
                .unwrap_or_else(|| die(format!("no token {s}")))
        };
        opt.suffix = Some(engine::spec::suffix::SuffixPolicy::auto([
            id("<think>"),
            id("</think>"),
            id("<tool_call>"),
            id("</tool_call>"),
        ]));
    }
    if flag("--no-call-margins") {
        if let Some(p) = opt.suffix.as_mut() {
            p.call_depth = None;
        }
    } else if let Some(m) = arg("--call-margins") {
        let v: Vec<f32> = m.split(',').filter_map(|x| x.parse().ok()).collect();
        let (Some(p), &[a, b, c]) = (opt.suffix.as_mut(), v.as_slice()) else {
            die(format!(
                "--call-margins {m}: three numbers, and --suffix auto"
            ));
        };
        if p.marks.is_none() {
            die("--call-margins needs --suffix auto".into());
        }
        p.call_depth = Some(engine::spec::Depth::Margins3([a, b, c]));
    }
    app.chunk = opt.chunk.clone();
    if n == 0 {
        opt.suffix = None;
    }
    if let Some(name) = arg("--alias") {
        app.model_id = name;
    }
    let number = |k: &str| {
        arg(k).map(|v| {
            v.parse::<f32>()
                .ok()
                .filter(|x| x.is_finite())
                .unwrap_or_else(|| die(format!("{k} {v}: a number")))
        })
    };
    app.defaults = crate::api::SamplingOverrides {
        temp: number("--temp"),
        top_p: number("--top-p"),
        top_k: arg("--top-k").map(|v| {
            v.parse()
                .unwrap_or_else(|_| die(format!("--top-k {v}: a whole number")))
        }),
        present: number("--presence-penalty"),
    };
    app.reasoning_budget = args::budget(arg("--reasoning-budget")).unwrap_or_else(|e| die(e));
    app.unload_timeout =
        args::wait_seconds("--unload-timeout", arg("--unload-timeout")).unwrap_or_else(|e| die(e));
    app.no_tools_note = flag("--no-tools-note");
    if let Some(v) = &opt.vision {
        let m = model::gguf::Model::open(&v.mmproj).unwrap_or_else(|e| die(e.to_string()));
        app.vision = Some(crate::api::VisionApi {
            cfg: vision::Config::from_gguf(&m).unwrap_or_else(|e| die(e.to_string())),
            min_tokens: image_min,
            max_tokens: image_max,
            strict_max: image_strict_max,
            cap: image_cap,
        });
    }
    let special = app.tok.special_ids();
    if flag("--print-plan") {
        engine_worker::placement::print(&w, &opt, &special, arg("--heap-snapshot"))
            .unwrap_or_else(|e| die(e));
        return None;
    }
    app.placement = opt.placement.report.clone();
    let effective = if opt.shortlist == 0 {
        0
    } else {
        engine::decode::Decoder::shortlist_static_len(
            &engine::spec::shortlist_ids(&special, opt.shortlist),
            engine::spec::SHORTLIST_RING,
        )
        .unwrap_or_else(|e| die(format!("--shortlist {shortlist} failed validation. {e}")))
    };
    if effective != opt.shortlist {
        eprintln!("amd-engine-server: --shortlist {shortlist} uses {effective} static tokens");
    }
    let exe = std::env::current_exe().ok();
    let persist = checkpoint.is_some() && engine_worker::snapshot::supported(&opt);
    app.config = serde_json::json!({
        "profile": w.layout.name(),
        "offline":flag("--offline"),
        "diagnostics":flag("--diagnostics"),
        "model_source":model::model_source(arg("--model").is_some()),
        "mtp_active":opt.depth.drafts()>0,
        "ngram": profile::ngram(&w, flag("--hash-weights")),
        "sampling": profile::sampling(&app),
        "mmproj": opt.vision.as_ref().map(|_| true),
        "image_tokens": opt.vision.as_ref().map(|_| [image_min, image_max, image_cap]),
        "image_strict_max": opt.vision.as_ref().map(|_| image_strict_max),
        "mtp_block": if n==0 {"disabled"} else {mtp.name()},
        "reasoning_budget": app.reasoning_budget,
        "no_tools_note": app.no_tools_note,
        "kv": if opt.kv_q8 { "q8_0" } else { "f16" },
        "seqs": opt.seqs,
        "h20_side": opt.seqs == 1 && opt.kv_q8 && opt.vision.is_none() && std::env::var("AMD_H20_SIDE").as_deref()==Ok("1"),
        "host_expert_layers": opt.host_expert_layers,
        "ctx": ctx_class,
        "seq_ctx": opt.ctx,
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
        "binary": exe.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy()),
        "binary_mtime": exe
            .and_then(|p| std::fs::metadata(p).ok()?.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs()),
    });
    opt.placement.describe_config(&mut app.config);
    profile::swarm(&mut app.config, &addr).unwrap_or_else(|e| die(e));
    profile::controller(&mut app, &w.model).unwrap_or_else(|e| die(e));
    if flag("--print-config") {
        let mut config = app.config;
        config["model"] = serde_json::json!(w.model.files[0].path);
        config["ctx"] = serde_json::json!(ctx_class);
        config["alias"] = serde_json::json!(app.model_id);
        println!("{}", serde_json::to_string_pretty(&config).unwrap());
        return None;
    }
    if let Some((dir, lease)) = checkpoint {
        if persist {
            match engine_worker::snapshot::Snapshot::new(dir, lease, &app.config, &w) {
                Ok(snapshot) => opt.snapshot = Some(snapshot),
                Err(e) => eprintln!("engine: cannot identify checkpoint build: {e}"),
            }
        }
        app.config["native_checkpoint"] = serde_json::json!(opt.snapshot.is_some());
    }
    gpu::validate_device().unwrap_or_else(|e| die(e.to_string()));
    let stopped = app.stopped.clone();
    let eog = app.eog.clone();
    opt.turn_start = app.tok.token_id("<|im_start|>");
    opt.system_role = match app.tok.encode("system", false)[..] {
        [id] => Some(id),
        _ => None,
    };
    let worker = std::thread::Builder::new()
        .name("engine".into())
        .spawn(move || engine_worker::run(rx, w, eog, special, opt, loaded, stopped))
        .unwrap();

    Some((addr, router(Arc::new(app)), worker))
}
