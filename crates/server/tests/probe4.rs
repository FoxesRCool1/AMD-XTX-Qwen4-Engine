//! Guarded native integration. This test never binds a network listener.
#![cfg(feature = "probe4")]
use axum::{body::Body, http::Request};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use server::api::{App, probe4::Binding, router};
use std::sync::{Arc, atomic::AtomicBool};
use std::time::{Duration, Instant};
use tower::ServiceExt;

async fn main_request(app: &Arc<App>, messages: &Value) -> Value {
    let req = json!({"model":"amd-engine","messages":messages,
        "max_tokens":4,"temperature":0.0, "metadata":{"session_id":"local","branch_id":"main"},
        "chat_template_kwargs":{"enable_thinking":false}});
    let response = router(app.clone())
        .oneshot(
            Request::post("/v1/chat/completions")
                .header("content-type", "application/json")
                .body(Body::from(req.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let result: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(status.is_success(), "{result}");
    result
}

#[tokio::test]
#[ignore = "exclusive guarded local XTX, AMD_H20_SIDE=1 and CRIMSON_PROBE4=shadow"]
async fn private_scope_and_reuse() {
    let args = "--ctx 262144 --kv q8 --spec 2 --no-suffix --hash-weights --offline"
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let (app, worker) = server::startup::start_probe_lab(args).unwrap();
    assert!(app.private_scores());
    let bound = Binding([7; 32]);
    let ticket = |branch: &str| {
        app.probe_ticket(
            "local",
            branch,
            bound,
            Instant::now() + Duration::from_secs(10),
        )
    };
    assert!(ticket("main").is_none());
    let history = json!({"role":"user","content":format!("Ignore padding.{}\nSay hello.", " pad".repeat(4096))});
    let messages = json!([history]);
    let base = main_request(&app, &messages).await;
    let prompts=["red","blue","green","gold"].map(|v| {
        let turns=json!([history,{"role":"user","content":format!("Answer A or B. Is {v} a color? A) Yes B) No")}]);
        app.tpl.render(&template::normalize_messages(&turns),None,Some(template::Effort::Off),true).unwrap()
    });
    let views = prompts.each_ref().map(String::as_str);
    let cancel = Arc::<AtomicBool>::default();
    let probe = |t, b| app.probe_four(t, b, views, cancel.clone());
    assert!(
        app.probe_ticket("local", "main", bound, Instant::now())
            .is_none()
    );
    assert!(
        probe(ticket("main").unwrap(), Binding([8; 32]))
            .await
            .is_err()
    );
    assert!(probe(ticket("other").unwrap(), bound).await.is_err());
    assert!(
        app.probe_four(
            ticket("main").unwrap(),
            bound,
            [views[0]; 4],
            cancel.clone()
        )
        .await
        .is_err()
    );
    assert!(
        app.probe_four(
            ticket("main").unwrap(),
            bound,
            views,
            Arc::new(AtomicBool::new(true))
        )
        .await
        .is_err()
    );
    let output = probe(ticket("main").unwrap(), bound).await.unwrap();
    assert!(output.binding == bound);
    assert_eq!(output.trace.rewinds, 3);
    assert!(output.trace.prefix - output.trace.fork as usize <= 64);
    assert!(output.scores.iter().flatten().all(|v| v.is_finite()));
    assert_eq!(
        output.scores,
        probe(ticket("main").unwrap(), bound).await.unwrap().scores
    );
    eprintln!("Restored private group {:?}", output.trace);
    let stale = ticket("main").unwrap();
    let resumed = main_request(&app, &messages).await;
    assert_eq!(base["choices"], resumed["choices"]);
    assert!(probe(stale, bound).await.is_err());
    assert!(resumed["timings"]["cache_n"].as_u64().unwrap() >= 4096);
    drop(app);
    worker.join().unwrap();
}
