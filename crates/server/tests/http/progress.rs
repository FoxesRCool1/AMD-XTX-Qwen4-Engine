use super::*;
use server::worker::PromptProgress;

async fn slots(service: &Router) -> Vec<Value> {
    let response = service
        .clone()
        .oneshot(Request::get("/slots").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&body).unwrap()
}

async fn slot(service: &Router) -> Value {
    slots(service).await.remove(0)
}

async fn chunk(body: &mut Body) -> Value {
    let frame = tokio::time::timeout(Duration::from_secs(1), body.frame())
        .await
        .expect("progress must arrive before the first token")
        .unwrap()
        .unwrap()
        .into_data()
        .unwrap();
    let data = events(std::str::from_utf8(&frame).unwrap());
    serde_json::from_str(&data[0]).unwrap()
}

#[tokio::test]
async fn progress_is_live_and_belongs_to_the_running_job() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut app = App::new(fixture::model(), 4096, tx, Arc::default()).unwrap();
    app.set_slot_capacity(2);
    app.stream_wait = Duration::ZERO;
    let app = Arc::new(app);
    let service = router(app.clone());
    let start = async |text: &str, progress: bool| {
        let request = json!({
            "messages":user(text), "stream":true, "return_progress":progress,
            "stream_options":{"include_usage":true}, "chat_template_kwargs":{"enable_thinking":false}
        });
        let response = service
            .clone()
            .oneshot(
                Request::post("/v1/chat/completions")
                    .body(Body::from(request.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let Command::Gen(job) = rx.try_recv().unwrap() else {
            panic!()
        };
        (job, response.into_body())
    };
    let (mut job, mut body) = start(&"long ".repeat(100), true).await;
    let waiting = slots(&service).await;
    assert_eq!(waiting.len(), 2, "{waiting:?}");
    assert!(
        waiting
            .iter()
            .all(|s| s["is_processing"] == false && s["queued"] == 1)
    );
    let total = job.req.prompt.len();
    let mut p = PromptProgress {
        total,
        cache: 100,
        processed: 200,
        elapsed: Duration::from_millis(850),
    };
    job.sink.assigned(0, p);
    let role = chunk(&mut body).await;
    assert_eq!(role["choices"][0]["delta"]["role"], "assistant");
    let update = chunk(&mut body).await;
    assert_eq!(update["id"], role["id"]);
    assert_eq!(
        update["choices"],
        json!([{"index":0,"delta":{},"finish_reason":null}])
    );
    assert_eq!(
        update["prompt_progress"],
        json!({
            "total":total,"cache":100,"processed":200,"time_ms":850
        })
    );

    let (mut other, other_body) = start("queued", false).await;
    let s = slot(&service).await;
    assert_eq!(s["is_processing"], true);
    assert_eq!(s["id_task"], 1);
    assert_eq!(s["n_prompt_tokens"], total);
    assert_eq!(s["n_prompt_tokens_processed"], 200);
    assert_eq!(s["n_prompt_tokens_cache"], 100);
    p.processed = total;
    p.elapsed = Duration::from_secs(1);
    job.sink.prompt_progress(p);
    assert_eq!(
        chunk(&mut body).await["prompt_progress"]["processed"],
        total
    );
    let answer = app.tok.encode("done", false);
    assert!(job.sink.tokens(&answer));
    assert_eq!(slot(&service).await["n_prompt_tokens_processed"], total);

    // The second job now starts alongside the first, without opting into SSE progress.
    other.sink.assigned(
        1,
        PromptProgress {
            total: other.req.prompt.len(),
            ..Default::default()
        },
    );
    let pair = slots(&service).await;
    assert_eq!(pair[0]["id_task"], 1);
    assert_eq!(pair[0]["next_token"][0]["n_decoded"], answer.len());
    assert_eq!(pair[1]["id_task"], 2);
    assert_eq!(pair[1]["next_token"][0]["n_decoded"], 0);
    assert_eq!(pair[1]["active"], 2);
    other
        .sink
        .finish(Err(Failure::Internal("interrupted".into())));
    let failed = other_body.collect().await.unwrap().to_bytes();
    assert!(
        !std::str::from_utf8(&failed)
            .unwrap()
            .contains("prompt_progress")
    );
    assert_eq!(slot(&service).await["id_task"], 1);
    job.sink.finish(Ok(GenStats {
        prompt_n: total - p.cache,
        cache_n: p.cache,
        predicted_n: answer.len(),
        ..Default::default()
    }));
    let tail = body.collect().await.unwrap().to_bytes();
    let tail = events(std::str::from_utf8(&tail).unwrap());
    assert_eq!(tail.last().unwrap(), "[DONE]");
    let parse = |i: usize| serde_json::from_str::<Value>(&tail[i]).unwrap();
    assert_eq!(parse(0)["choices"][0]["delta"]["content"], "done");
    assert_eq!(parse(1)["timings"]["cache_n"], 100);
    assert_eq!(parse(2)["usage"]["prompt_tokens"], total);
    let idle = slot(&service).await;
    assert_eq!(idle["is_processing"], false);
    for key in [
        "n_prompt_tokens",
        "n_prompt_tokens_cache",
        "n_prompt_tokens_processed",
    ] {
        assert_eq!(idle[key], 0);
    }
}

#[tokio::test]
async fn progress_requires_both_flags() {
    let r = transport("ok");
    for (stream, progress) in [
        (true, None),
        (true, Some(false)),
        (false, Some(true)),
        (true, Some(true)),
    ] {
        let mut req = json!({"messages":user("test"), "stream":stream});
        if let Some(flag) = progress {
            req["return_progress"] = json!(flag);
        }
        let (status, body) = call(&r, "POST", "/v1/chat/completions", Some(req)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body.contains("prompt_progress"),
            stream && progress == Some(true)
        );
        assert!(body.contains("timings"));
    }
}

#[tokio::test]
async fn load_failure_and_unload_preserve_capacity_without_occupying_slots() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut app = App::new(fixture::model(), 4096, tx, Arc::default()).unwrap();
    app.set_slot_capacity(2);
    app.stream_wait = Duration::ZERO;
    let service = router(Arc::new(app));
    let check = async |pending: usize| {
        let rows = slots(&service).await;
        assert_eq!(rows.len(), 2);
        for (i, r) in rows.iter().enumerate() {
            assert_eq!(r["id"], i);
            assert_eq!(r["capacity"], 2);
            assert_eq!(r["is_processing"], false);
            assert_eq!(r["active"], 0);
            assert_eq!(r["queued"], pending);
            assert_eq!(r["pending"], pending);
        }
        let r = service
            .clone()
            .oneshot(Request::get("/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let body = r.into_body().collect().await.unwrap().to_bytes();
        let status: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(status["pending"], pending);
        assert_eq!(status["loaded"], false);
    };
    check(0).await;
    let mut responses = Vec::new();
    for _ in 0..2 {
        let req = json!({"stream":true,"messages":user("pending")});
        responses.push(
            service
                .clone()
                .oneshot(
                    Request::post("/v1/chat/completions")
                        .body(Body::from(req.to_string()))
                        .unwrap(),
                )
                .await
                .unwrap(),
        );
    }
    check(2).await;
    let Command::Gen(failed) = rx.try_recv().unwrap() else {
        panic!()
    };
    failed
        .sink
        .finish(Err(Failure::Unavailable("cannot load".into())));
    check(1).await;
    drop(responses);
    let Command::Gen(cancelled) = rx.try_recv().unwrap() else {
        panic!()
    };
    assert!(cancelled.cancel.load(Ordering::Relaxed));
    cancelled.sink.finish(Ok(GenStats::default()));
    check(0).await;

    let release = service
        .clone()
        .oneshot(Request::post("/unload").body(Body::empty()).unwrap());
    let worker = async {
        let command = loop {
            if let Ok(c) = rx.try_recv() {
                break c;
            }
            tokio::task::yield_now().await;
        };
        check(0).await;
        command.unloaded();
    };
    let (response, ()) = tokio::time::timeout(Duration::from_secs(2), async {
        tokio::join!(release, worker)
    })
    .await
    .unwrap();
    assert_eq!(response.unwrap().status(), StatusCode::OK);
    check(0).await;
}

#[tokio::test]
async fn rotation_rejects_exclusive_and_overflow_requests_before_admission() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut app = App::new(fixture::model(), 32768, tx, Arc::default()).unwrap();
    app.set_slot_capacity(5);
    app.config["experimental_seqs"] = json!(true);
    app.stream_wait = Duration::ZERO;
    let app = Arc::new(app);
    let service = router(app.clone());
    for (field, val) in [
        ("cache_prompt", json!(false)),
        ("swarm", json!({})),
        ("swarm_pair", json!({})),
        ("h20_side", json!(1)),
        ("native_checkpoint", json!(true)),
        ("max_tokens", json!(32768)),
        ("n_predict", json!(u64::MAX)),
        ("max_completion_tokens", json!(32769)),
    ] {
        let mut req = json!({"messages":user("boundary"),"stream":true});
        req[field] = val;
        let response = service
            .clone()
            .oneshot(
                Request::post("/v1/chat/completions")
                    .body(Body::from(req.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{field}");
        assert_eq!(app.pending(), 0);
        assert!(rx.try_recv().is_err());
    }
    assert!(
        slots(&service)
            .await
            .iter()
            .all(|r| r["capacity"] == 5 && r["decode_width"] == 0)
    );
}
