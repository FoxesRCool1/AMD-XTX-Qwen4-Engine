//! amd-engine-server: the engine behind an OpenAI-compatible endpoint.
//!
//! `amd-engine-server --help` prints the options (`args::USAGE`); an argument the server does not know
//! is refused.
//!
//! `--margins` takes three numbers with `--spec 3` (TODO S2). `--suffix K` (TODO C3): a round whose last
//! K ≥ 3 tokens occurred earlier in the sequence verifies the tokens that followed instead of MTP drafts;
//! `--suffix auto` (TODO C4, the default) by region: never in thinking, from 8 matched tokens in answer
//! text, from 6 inside a tool call; `--no-suffix` = MTP drafts only. With `auto`, MTP rounds inside a tool
//! call draft 3 and verify them by margins 0.5,1,2 (TODO Z6); `--call-margins a,b,c` sets others,
//! `--no-call-margins` keeps the request's depth there too.
//!
//! `--prefill` (TODO F7): the number format of the prompt pass. `f16` (the default since 2026-12-09) = one
//! product on f16 operands per multiply; `split` = operands in two f16 parts (the default before, about
//! 1.4× slower on a cold prompt); `dense` = single f16 for the dense products only. `PF_F16` in the
//! environment overrides it.
//!
//! `--round-log FILE` (TODO B6): append one JSON line per generation round (draft source, drafts made /
//! verified / accepted, their margins, certain rejection by the draft shortlist, draft / verify / round
//! ms) to FILE.
//!
//! `--mmproj FILE` (TODO V): image input. `image_url` parts (data: URIs, base64) are encoded by the vision
//! tower of FILE into 8 … 4096 embeddings each (`--image-min-tokens` / `--image-max-tokens`, both 1024 by
//! default as on the llama.cpp route). Without it nothing of vision is built and an image part is refused.
//! `--vision-reserve MIB` (TODO V11): the tower's weights (849 MiB) go on the card as far as the device
//! heap, after the model is loaded, has more than MIB free (at least 256); the rest is copied from host
//! memory for every image that is encoded. A value above the free heap keeps all of them in host memory.
//!
//! The model (`--model`, `AMD_ENGINE_MODEL`, or the places `gguf::locate` looks in) is opened at start for the
//! tokenizer and the chat template; it is loaded into VRAM by the first chat request, and only if the
//! card has room (the same budget check as every engine run). Nothing touches the GPU before that.

mod args;

use server::api::{App, router};
use server::engine_worker::{self, Options};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

fn die(msg: String) -> ! {
    eprintln!("amd-engine-server: {msg}");
    std::process::exit(2)
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match args::check(&a).unwrap_or_else(|e| die(e)) {
        args::Early::Help => return print!("{}", args::USAGE),
        args::Early::Version => return println!("amd-engine-server {}", env!("CARGO_PKG_VERSION")),
        args::Early::ListDevices => {
            let all = gpu::devices().unwrap_or_else(|e| die(e.to_string()));
            return all.iter().for_each(|d| println!("{d}"));
        }
        args::Early::Serve => {}
    }
    args::check_prefill_chunk().unwrap_or_else(|e| die(e));
    let arg = |k: &str| {
        a.iter().position(|x| x == k).map(|i| {
            a.get(i + 1)
                .cloned()
                .unwrap_or_else(|| die(format!("{k} needs a value")))
        })
    };
    let parsed = |k: &str, d: &str| arg(k).unwrap_or_else(|| d.to_string());
    let mut opt = Options::serving();
    if let Some(d) = arg("--device") {
        gpu::select_device(&d);
    }
    opt.host_expert_layers = parsed("--host-expert-layers", "0")
        .parse()
        .ok()
        .filter(|&n| n <= engine::decode::N_LAYER)
        .unwrap_or_else(|| die("--host-expert-layers: 0 to 40".into()));
    if opt.host_expert_layers > 0 {
        eprintln!(
            "amd-engine-server: experimental host experts in {} layers, expect slower inference",
            opt.host_expert_layers
        );
    }
    opt.ctx = match parsed("--ctx", "131072").as_str() {
        // smaller than every measured configuration: for a desktop that needs the VRAM
        "16384" => 16384,
        "32768" => 32768,
        "65536" => 65536,
        "131072" => 131072,
        // tiered K/V cache (TODO T2): the K/V history in host memory, a ring of it on the card
        "262144" => 262144,
        o => die(format!("--ctx {o}: 16384, 32768, 65536, 131072 or 262144")),
    };
    opt.kv_q8 = match parsed("--kv", if opt.ctx > 65536 { "q8" } else { "f16" }).as_str() {
        "q8" => true,
        "f16" => false,
        o => die(format!("--kv {o}: q8 or f16")),
    };
    // TODO MA2: resident sequences share the card memory of one context
    opt.seqs = match parsed("--seqs", "1").as_str() {
        "1" => 1,
        "2" => 2,
        o => die(format!("--seqs {o}: 1 or 2")),
    };
    let ctx_class = opt.ctx;
    (opt.ctx, opt.hot) = engine::decode::seq_room(ctx_class, opt.kv_q8, opt.seqs);
    let n: usize = match parsed("--spec", "2").parse() {
        Ok(d) if d <= 3 => d,
        _ => die("--spec: 0 to 3".into()),
    };
    // margins: two gate depth 2 (default 0.5,1), three gate depth 3 (TODO S2); a count that does not
    // match the depth is ignored
    let mut margins = if n == 2 { opt.depth.margins() } else { None };
    if a.iter().any(|x| x == "--no-margins") {
        margins = None;
    } else if let Some(m) = arg("--margins") {
        let v: Vec<f32> = m.split(',').filter_map(|x| x.parse().ok()).collect();
        if !(2..=3).contains(&v.len()) {
            die(format!("--margins {m}: two or three numbers, e.g. 0.5,1"));
        }
        margins = Some(v);
    }
    opt.depth = engine::spec::Depth::from_parts(n, margins.as_deref());
    // `auto` (the default since TODO C4) needs the marker ids: resolved once the model file is open
    let suffix_arg = if a.iter().any(|x| x == "--no-suffix") {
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
    opt.shortlist = parsed("--shortlist", "40960")
        .parse()
        .unwrap_or_else(|_| die("--shortlist: a number".into()));
    opt.idle = arg("--idle-unload").map(|s| {
        Duration::from_secs(
            s.parse()
                .unwrap_or_else(|_| die("--idle-unload: seconds".into())),
        )
    });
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
    opt.preload = a.iter().any(|x| x == "--preload");
    opt.round_log = arg("--round-log").map(std::path::PathBuf::from);
    let format = parsed("--prefill", "f16");
    engine::decode::set_prefill_format(
        engine::decode::PrefillFormat::parse(&format)
            .unwrap_or_else(|| die(format!("--prefill {format}: f16, dense or split"))),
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
    if image_min > image_max {
        die("--image-min-tokens is above --image-max-tokens".into());
    }
    // The tower is built for the largest image whose scratch fits the prefill scratch it borrows: more
    // than --image-max-tokens, which an upscaled image can pass (see `VisionApi::cap`).
    let mut image_cap = 0;
    opt.vision = arg("--mmproj").map(|p| {
        let m = model::gguf::Model::open(&p).unwrap_or_else(|e| die(format!("cannot open {p}: {e}")));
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
        server::tower::VisionOptions {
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
    let addr = format!(
        "{}:{}",
        parsed("--host", "127.0.0.1"),
        parsed("--port", "8090")
    );

    let path = arg("--model").map_or_else(
        || model::gguf::locate::find_model().unwrap_or_else(|e| die(e)),
        std::path::PathBuf::from,
    );
    let w = Arc::new(
        model::Weights::open(&path)
            .unwrap_or_else(|e| die(format!("cannot open {}: {e}", path.display()))),
    );
    let mtp = model::verify::mtp_revision(&w.model, w.cfg.n_layer);
    if mtp != model::verify::MtpRevision::Update20261207 {
        eprintln!(
            "amd-engine-server: the MTP block of {} is the {}; the measured speeds need the update of 2026-12-07 (fewer drafts are accepted otherwise)",
            path.display(),
            mtp.name()
        );
    }
    if suffix_arg.as_deref() == Some("auto") {
        let tok = tokenizer::Tokenizer::from_gguf(&w.model).unwrap_or_else(|e| die(e));
        let id = |s: &str| {
            tok.token_id(s)
                .unwrap_or_else(|| die(format!("no token {s}")))
        };
        opt.suffix = Some(engine::spec::suffix::SuffixPolicy::auto([
            id("<think>"),
            id("</think>"),
            id("<tool_call>"),
            id("</tool_call>"),
        ]));
    }
    if a.iter().any(|x| x == "--no-call-margins") {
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
    let (tx, rx) = std::sync::mpsc::channel();
    let loaded = Arc::new(AtomicBool::new(false));
    let mut app =
        App::new(&w.model, opt.ctx as usize, tx, loaded.clone()).unwrap_or_else(|e| die(e));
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
    app.defaults = server::api::SamplingOverrides {
        temp: number("--temp"),
        top_p: number("--top-p"),
        top_k: arg("--top-k").map(|v| {
            v.parse()
                .unwrap_or_else(|_| die(format!("--top-k {v}: a whole number")))
        }),
        present: number("--presence-penalty"),
    };
    app.reasoning_budget = arg("--reasoning-budget").map(|s| {
        s.parse()
            .ok()
            .filter(|&n| n > 0)
            .unwrap_or_else(|| die("--reasoning-budget: a number of tokens".into()))
    });
    app.no_tools_note = a.iter().any(|x| x == "--no-tools-note");
    if let Some(v) = &opt.vision {
        let m = model::gguf::Model::open(&v.mmproj)
            .unwrap_or_else(|e| die(format!("cannot open {}: {e}", v.mmproj.display())));
        app.vision = Some(server::api::VisionApi {
            cfg: vision::Config::from_gguf(&m).unwrap_or_else(|e| die(e.to_string())),
            min_tokens: image_min,
            max_tokens: image_max,
            cap: image_cap,
        });
    }
    let exe = std::env::current_exe().ok();
    app.config = serde_json::json!({
        "mmproj": opt.vision.as_ref().map(|_| true),
        "image_tokens": opt.vision.as_ref().map(|_| [image_min, image_max, image_cap]),
        "mtp_block": mtp.name(),
        "reasoning_budget": app.reasoning_budget,
        "no_tools_note": app.no_tools_note,
        "kv": if opt.kv_q8 { "q8_0" } else { "f16" },
        "seqs": opt.seqs,
        "host_expert_layers": opt.host_expert_layers,
        "seq_ctx": opt.ctx,
        "kv_hot": opt.hot,
        "spec_depth": opt.depth.drafts(),
        "margins": opt.depth.margins(),
        "suffix": opt.suffix.map(|p| p.min_k),
        "call_margins": opt.suffix.and_then(|p| p.call_depth).and_then(|d| d.margins()),
        "shortlist": opt.shortlist,
        "prefill_chunk_tokens": null,
        "prefill_format": engine::decode::prefill_format().name(),
        "prefill_scratch_bytes": null,
        "prefill_dense_correction": std::env::var("PF_DENSE_CORRECTION").as_deref().unwrap_or("both"),
        "prefill_expert_correction": std::env::var("PF_EXPERT_CORRECTION").as_deref().unwrap_or("both"),
        "park": opt.park,
        "park_budget_bytes": opt.park_budget,
        "host_cache_budget_bytes": opt.host_cache_budget,
        "resident_host_kv_bytes": resident,
        "idle_unload_s": opt.idle.map(|d| d.as_secs()),
        "round_log": opt.round_log.as_ref().map(|_| true),
        "binary": exe.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy()),
        "binary_mtime": exe
            .and_then(|p| std::fs::metadata(p).ok()?.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs()),
    });
    let (eog, special) = (app.eog.clone(), app.tok.special_ids());
    opt.turn_start = app.tok.token_id("<|im_start|>");
    opt.system_role = match app.tok.encode("system", false)[..] {
        [id] => Some(id),
        _ => None,
    };
    let worker = std::thread::Builder::new()
        .name("engine".into())
        .spawn(move || engine_worker::run(rx, w, eog, special, opt, loaded))
        .unwrap();

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let listener = tokio::net::TcpListener::bind(&addr)
            .await
            .unwrap_or_else(|e| die(format!("cannot listen on {addr}: {e}")));
        if !listener.local_addr().is_ok_and(|a| a.ip().is_loopback()) {
            eprintln!("amd-engine-server: warning: non-loopback listener without authentication. Restrict access to trusted clients.");
        }
        eprintln!("amd-engine-server: listening on http://{addr}");
        let serve = axum::serve(listener, router(Arc::new(app)));
        let mut term =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
        tokio::select! {
            r = serve => r.unwrap(),
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    });
    // Dropping the runtime drops every connection: running requests are cancelled, the job channel
    // closes, and the engine thread frees the card before the process ends.
    drop(rt);
    worker.join().unwrap();
}
