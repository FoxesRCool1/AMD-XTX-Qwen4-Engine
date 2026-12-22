use super::*;
use std::collections::HashSet;

#[tokio::test]
async fn request_ids_cover_concurrent_errors_and_successes() {
    let r = transport("ok");
    let mut ids = HashSet::new();
    for path in [CHAT, MESSAGES] {
        let (a, b, c) = tokio::join!(
            post(&r, path, json!({})),
            post(&r, path, json!({"messages":user("hi")})),
            post(&r, path, json!({"messages":user("hi"),"stream":true}))
        );
        assert_eq!((a.0.as_u16(), b.0.as_u16(), c.0.as_u16()), (400, 200, 200));
        for (_, h, _) in [a, b, c] {
            let id = h["x-request-id"].to_str().unwrap();
            assert_ne!(id, "untrusted");
            assert!(ids.insert(id.to_string()));
        }
    }
}

fn options() -> Value {
    json!({"include_timings":true,"include_context":true,"include_cache_details":true,
        "include_reasoning_usage":true,"include_progress":true})
}

#[tokio::test]
async fn all_extensions_are_opt_in_and_use_the_accepted_plan() {
    let r = scripted(
        fixture::model(),
        131072,
        "go</think>ok",
        Duration::from_secs(2),
        None,
        false,
    );
    r.script.lock().unwrap().cache_n = 8000;
    for path in [CHAT, MESSAGES] {
        for stream in [false, true] {
            let req = json!({"messages":user(&"p".repeat(129999)),"max_tokens":8192,
                "stream":stream,"crimson_options":options()});
            let (s, h, raw) = post(&r, path, req).await;
            assert_eq!(s, 200, "{raw}");
            let rows = if stream {
                frames(&raw)
            } else {
                vec![serde_json::from_str(&raw).unwrap()]
            };
            let data: Vec<_> = rows
                .iter()
                .filter_map(|v| v.get("crimson"))
                .filter(|v| v["context"].is_object())
                .collect();
            assert_eq!(data.len(), 1, "{raw}");
            let d = data[0];
            assert_eq!(d["request_id"], h["x-request-id"].to_str().unwrap());
            assert_eq!(
                d["context"],
                json!({"capacity":131072,"prompt_tokens":130000,"remaining_tokens":1072,
                "requested_max_tokens":8192,"effective_max_tokens":1072,"reduction_reason":"context"})
            );
            assert_eq!(d["reasoning_tokens"], 2);
            assert_eq!(
                d["cache"],
                json!({"fresh_tokens":122000,"cached_tokens":8000,"image_tokens":0})
            );
            assert_eq!(d["timings"]["queue_ms"], 62.5);
            assert_eq!(d["timings"]["ttft_ms"], 500.0);
            assert!(d["timings"].get("cache_events").is_none());
            let progress: Vec<_> = rows
                .iter()
                .filter_map(|v| {
                    v.get("prompt_progress")
                        .or_else(|| v.pointer("/crimson/prompt_progress"))
                })
                .collect();
            assert_eq!(progress.len(), usize::from(stream));
            if stream {
                assert_eq!(progress[0]["cache"], 8000);
                assert_eq!(progress[0]["processed"], 130000);
            }
            let bare = answer(
                &r,
                path,
                json!({"messages":user(&"a".repeat(8192))}),
                stream,
            )
            .await;
            assert!(
                bare.iter()
                    .all(|v| v.get("crimson").is_none() && v.get("prompt_progress").is_none())
            );
        }
    }
}

#[tokio::test]
async fn output_limit_precedence_is_reported_without_changing_it() {
    let r = transport("ok");
    for (fields, requested) in [
        (json!({}), None),
        (json!({"n_predict":7}), Some(7)),
        (json!({"n_predict":7,"max_tokens":6}), Some(6)),
        (
            json!({"max_completion_tokens":5,"max_tokens":6,"n_predict":7}),
            Some(5),
        ),
        (json!({"max_tokens":-1}), None),
    ] {
        let mut req = fields;
        req["messages"] = user("hello");
        req["crimson_options"] = json!({"include_context":true});
        let v = answer(&r, CHAT, req, false).await.remove(0);
        let c = &v["crimson"]["context"];
        assert_eq!(c["requested_max_tokens"], json!(requested));
        assert_eq!(c["effective_max_tokens"], requested.unwrap_or(4090));
        assert_eq!(c["reduction_reason"], Value::Null);
        assert!(v["crimson"].get("timings").is_none());
    }
}

#[tokio::test]
async fn bad_diagnostics_are_request_errors() {
    for p in [CHAT, MESSAGES] {
        reject(
            &transport("ok"),
            p,
            json!({"messages":user("hi"),"crimson_options":{"include_context":"yes"}}),
            "crimson_options.include_context",
        )
        .await;
    }
}

#[tokio::test]
async fn capabilities_do_not_depend_on_load_or_profile() {
    for (profile, ctx) in [("fixture-a", 4096), ("fixture-b", 8192)] {
        let (tx, _rx) = std::sync::mpsc::channel();
        let mut app = App::new(fixture::model(), ctx, tx, Arc::default()).unwrap();
        app.config = json!({"profile":profile,"capabilities":{"schema":1,"tools":true,"internal_positions":0,"parallel_calls":true,"custom":"keep"}});
        let app = Arc::new(app);
        let service = router(app.clone());
        for loaded in [false, true] {
            app.loaded.store(loaded, Ordering::Release);
            let response = service
                .clone()
                .oneshot(Request::get("/v1/models").body(Body::empty()).unwrap())
                .await
                .unwrap();
            let raw = response.into_body().collect().await.unwrap().to_bytes();
            let v: Value = serde_json::from_slice(&raw).unwrap();
            let meta = &v["data"][0]["meta"];
            assert_eq!(meta["n_ctx"], ctx);
            assert_eq!(meta["engine"]["profile"], profile);
            let c = &meta["engine"]["capabilities"];
            assert_eq!(c["custom"], "keep");
            assert_eq!(c["schema"], 1);
            assert_eq!(c["internal_positions"], 0);
            for k in [
                "tools",
                "parallel_calls",
                "single_tool_call",
                "thinking",
                "prompt_progress",
                "reasoning_usage",
                "cache_usage",
                "context_details",
                "stop_sequence",
                "request_id",
            ] {
                assert_eq!(c[k], true, "{k}");
            }
            for k in [
                "strict_json_schema",
                "strict_tools",
                "logprobs",
                "logit_bias",
                "cancel_by_id",
            ] {
                assert_eq!(c[k], false, "{k}");
            }
        }
    }
}

#[tokio::test]
async fn unsupported_routes_and_ignored_metadata() {
    let r = transport("ok");
    for (method, path) in [
        ("GET", "/props"),
        ("POST", "/v1/completions"),
        ("POST", "/v1/responses"),
        ("POST", "/v1/requests/example/cancel"),
        ("POST", "/cancel"),
    ] {
        let (status, _) = call(&r, method, path, None).await;
        assert_eq!(status, 404, "{path}");
    }
    for path in [CHAT, MESSAGES] {
        answer(&r,path,json!({"messages":user("hi"),"metadata":{"user_id":"example"},"vendor_hint":true,"logprobs":false,"top_logprobs":0,"logit_bias":{}}),false).await;
    }
}

#[tokio::test]
async fn unsupported_logprobs() {
    for path in [CHAT, MESSAGES] {
        reject(
            &transport("ok"),
            path,
            json!({"messages":user("hi"),"logprobs":true}),
            "logprobs",
        )
        .await;
    }
}
#[tokio::test]
async fn unsupported_top_logprobs() {
    for path in [CHAT, MESSAGES] {
        reject(
            &transport("ok"),
            path,
            json!({"messages":user("hi"),"top_logprobs":3}),
            "top_logprobs",
        )
        .await;
    }
}
#[tokio::test]
async fn unsupported_logit_bias() {
    for path in [CHAT, MESSAGES] {
        reject(
            &transport("ok"),
            path,
            json!({"messages":user("hi"),"logit_bias":{"12":-10}}),
            "logit_bias",
        )
        .await;
    }
}

#[tokio::test]
async fn acknowledge_before_any_prefill_and_failure_after_headers() {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut app = App::new(fixture::model(), 4096, tx, Arc::default()).unwrap();
    app.config["h20_side"] = json!(true);
    app.stream_wait = Duration::from_secs(30);
    let service = router(Arc::new(app));
    let req = json!({"messages":user("hi"),"stream":true,"h20_admit":true,
        "metadata":{"session_id":"fixture","branch_id":"main"}});
    let res = tokio::time::timeout(
        Duration::from_secs(3),
        service.oneshot(
            Request::post(CHAT)
                .body(Body::from(req.to_string()))
                .unwrap(),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(res.status(), 200);
    let Command::Gen(job) = rx.try_recv().unwrap() else {
        panic!()
    };
    job.sink
        .finish(Err(Failure::Unavailable("fixture failure".into())));
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let raw = std::str::from_utf8(&bytes).unwrap();
    let rows = frames(raw);
    assert_eq!(rows.last().unwrap()["error"]["type"], "unavailable_error");
    assert!(!raw.contains("[DONE]"));
}

#[tokio::test]
async fn worker_failure_before_headers_is_an_http_error() {
    let r = transport("");
    r.script.lock().unwrap().fail = Some(Failure::Unavailable("fixture refused".into()));
    for path in [CHAT, MESSAGES] {
        for stream in [false, true] {
            let (s, h, raw) = post(&r, path, json!({"messages":user("hi"),"stream":stream})).await;
            assert_eq!(s, 503);
            assert!(h.contains_key("x-request-id"));
            let e: Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(
                e["error"]["type"],
                if path == CHAT {
                    "unavailable_error"
                } else {
                    "api_error"
                }
            );
        }
    }
}
