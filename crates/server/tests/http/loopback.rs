//! Model-free loopback fixture. The script controls only the generator.
use super::fixture;

use axum::{Json, extract::State, routing::post};
use serde_json::{Value, json};
use server::api::{App, VisionApi, router};
use server::worker::{Command, Failure, GenStats, Job, PromptProgress};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Scripts = Arc<Mutex<HashMap<u32, Value>>>;

async fn control(State(scripts): State<Scripts>, Json(data): Json<Value>) -> Json<Value> {
    let mut scripts = scripts.lock().unwrap();
    let Some(key) = data["seed"].as_u64().and_then(|n| u32::try_from(n).ok()) else {
        return Json(Value::Null);
    };
    if let Some(script) = data.get("script") {
        scripts.insert(key, script.clone());
    }
    Json(scripts.get(&key).cloned().unwrap_or_default())
}

fn generate(app: &App, scripts: &Scripts, job: Job) {
    let Job {
        req,
        mut sink,
        cancel,
        ..
    } = job;
    let key = req.seed.unwrap_or_default();
    let total = req.prompt.len();
    let script = {
        let mut scripts = scripts.lock().unwrap();
        let Some(s) = scripts.get_mut(&key) else {
            sink.finish(Err(Failure::Internal("missing script".into())));
            return;
        };
        s["seen"] = json!({
            "total":total, "budget":req.think_budget.as_ref().map(|b|b.n),
            "cache":req.cache_prompt, "max":req.max_tokens,
            "images":req.images.len(),
            "marked":String::from_utf8_lossy(&app.tok.decode(&req.prompt)).contains("[tool_error]")
        });
        s.clone()
    };
    if script["fail"] == "early" {
        sink.finish(Err(Failure::Unavailable("scripted refusal".into())));
        return;
    }
    let cache = total.min(script["cached"].as_u64().unwrap_or_default() as usize);
    for processed in [cache, total] {
        sink.prompt_progress(PromptProgress {
            total,
            cache,
            processed,
            ..Default::default()
        });
    }
    let start = Instant::now();
    if let Some(peer) = script["peer"].as_u64() {
        while scripts
            .lock()
            .unwrap()
            .get(&(peer as u32))
            .is_none_or(|s| s["seen"].is_null())
        {
            if start.elapsed() > Duration::from_secs(5) {
                sink.finish(Err(Failure::Internal("missing concurrent request".into())));
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    if script["disconnect"] == true {
        while !cancel.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(1));
        }
        scripts.lock().unwrap().get_mut(&key).unwrap()["cancelled"] =
            json!(cancel.load(Ordering::Acquire));
        sink.finish(Ok(GenStats::default()));
        return;
    }
    let mut ids = app
        .tok
        .encode(script["reply"].as_str().unwrap_or_default(), true);
    ids.push(app.eog[0]);
    let mut predicted_n = 0;
    for id in ids.iter().take(req.max_tokens) {
        predicted_n += 1;
        if !sink.tokens(&[*id]) {
            break;
        }
    }
    if script["fail"] == "late" {
        sink.finish(Err(Failure::Internal("scripted failure".into())));
        return;
    }
    sink.finish(Ok(GenStats {
        prompt_n: total - cache,
        cache_n: cache,
        prefix_n: cache,
        predicted_n,
        eog: predicted_n == ids.len(),
        prompt_s: 0.25,
        predicted_s: 0.5,
        queue_s: 0.001,
        first_s: 0.26,
        total_s: 0.751,
        image_n: req.images.len(),
        image_encoded: req.images.len(),
        ..Default::default()
    }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "run via tools/api_compat/run.py"]
async fn matrix_loopback() {
    let scripts = Scripts::default();
    let (tx, rx) = std::sync::mpsc::channel();
    let mut app = App::new(
        &fixture::vision_model(),
        131072,
        tx,
        Arc::new(AtomicBool::new(true)),
    )
    .unwrap();
    app.set_slot_capacity(2);
    app.stream_wait = Duration::from_millis(30);
    app.vision = Some(VisionApi {
        cfg: vision::Config {
            patch: 16,
            merge: 2,
            width: 1152,
            ff: 4304,
            layers: 27,
            heads: 16,
            head_dim: 72,
            proj: 2048,
            pos_side: 48,
            eps: 1e-6,
            mean: [0.5; 3],
            std: [0.5; 3],
        },
        min_tokens: 16,
        max_tokens: 16,
        strict_max: true,
        cap: 16,
    });
    let app = Arc::new(app);
    let worker = Arc::downgrade(&app);
    let controls = axum::Router::new()
        .route("/fixture", post(control))
        .with_state(scripts.clone());
    std::thread::spawn(move || {
        while let Ok(cmd) = rx.recv() {
            match cmd {
                Command::Gen(job) => {
                    let app = worker.upgrade().unwrap();
                    let scripts = scripts.clone();
                    std::thread::spawn(move || generate(&app, &scripts, job));
                }
                other => other.unloaded(),
            }
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let routes = router(app).merge(controls);
    let server = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
    let status = std::process::Command::new("python3")
        .arg("-B")
        .arg("../../tools/api_compat/run.py")
        .arg("--fixture-port")
        .arg(addr.port().to_string())
        .status()
        .unwrap();
    server.abort();
    assert!(status.success());
}
