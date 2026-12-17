use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

fn model() -> Value {
    json!({"id":"fixture","meta":{"chat_protocol":"amd-engine-chat-v1",
        "engine":{"seq_ctx":4096,"seqs":1},
        "capabilities":{"schema":1,"json_object":true,"tools":true}}})
}

async fn serve(router: axum::Router) -> (Backend, tokio::task::JoinHandle<()>) {
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    (
        Backend::http(port),
        tokio::spawn(async move { axum::serve(socket, router).await.unwrap() }),
    )
}

#[tokio::test]
async fn m07_reload_on_same_endpoint_revokes_bound_clones() {
    let count = Arc::new(AtomicUsize::new(0));
    let router = axum::Router::new().fallback(move |uri: axum::http::Uri| {
        assert_eq!(uri.path(), "/v1/models");
        let mut v = model();
        if count.fetch_add(1, Ordering::SeqCst) > 0 {
            v["meta"]["capabilities"]["tools"] = json!(false);
        }
        async move { json!({"data":[v]}).to_string() }
    });
    let (b, server) = serve(router).await;
    let old = b.config().await.unwrap();
    let clone = b.clone();
    assert!(
        b.config().await.is_err(),
        "accepted changed capabilities under the old identity"
    );
    let req = json!({"tools":[{"type":"function"}]});
    assert!(clone.prepare(&req).is_err());
    let fresh = Session::new(b.transport.clone(), Registry::default());
    let new = fresh.config().await.unwrap();
    assert_ne!(old["fingerprint"], new["fingerprint"]);
    assert_eq!(new["text_only"], true);
    assert!(fresh.prepare(&req).is_err());
    assert!(
        fresh
            .prepare(&json!({"messages":[{"role":"user","content":"ok"}]}))
            .is_ok()
    );
    server.abort();
}

#[tokio::test]
async fn json_requires_evidence_before_a_real_request() {
    let b = Backend::http(0);
    b.adapter.inspect(&b.transport, model()).await.unwrap();
    let req = json!({"response_format":{"type":"json_object"}});
    assert!(b.prepare(&req).is_err(), "declaration alone enabled JSON");
}

fn answer(text: &str) -> Value {
    json!({"choices":[{"message":{"content":text},"finish_reason":"stop"}],
           "usage":{"completion_tokens":4}})
}

fn report(b: &Backend) -> Value {
    b.capabilities(&invocation::defaults()).unwrap()
}

#[tokio::test]
async fn m06_declared_json_returning_prose_blocks_without_dispatch() {
    let count = Arc::new(AtomicUsize::new(0));
    let calls = count.clone();
    let router =
        axum::Router::new().fallback(move |uri: axum::http::Uri, body: axum::body::Bytes| {
            let response = match uri.path() {
                "/v1/models" => json!({"data":[model()]}),
                "/v1/chat/completions" => {
                    let request: Value = serde_json::from_slice(&body).unwrap();
                    let n = calls.fetch_add(1, Ordering::SeqCst);
                    assert!(request.get("tools").is_none() && request.get("metadata").is_none());
                    assert_eq!(request["max_tokens"], 32);
                    assert_eq!(request["stream"], false);
                    assert_eq!(request.get("response_format").is_some(), n == 1);
                    if n == 0 {
                        answer("MA04")
                    } else {
                        answer("Please run `echo` instead.")
                    }
                }
                _ => panic!("unexpected request"),
            };
            async move { response.to_string() }
        });
    let (b, server) = serve(router).await;
    b.config().await.unwrap();
    let row = |b: &Backend| report(b)["features"]["json_object"].clone();
    assert_eq!(row(&b)["backend"]["state"], "declared");
    assert_eq!(row(&b)["enabled"], false);
    let mut clone = b.clone();
    b.probe_json(32).await.unwrap();
    assert_eq!(row(&clone)["backend"]["state"], "blocked");
    assert_eq!(row(&clone)["enabled"], false);
    assert!(clone.probe_json(32).await.is_err());
    let req =
        json!({"response_format":{"type":"json_object"},"tools":[{"function":{"name":"echo"}}]});
    assert!(clone.complete(&req).await.is_err());
    assert_eq!(count.load(Ordering::SeqCst), 2);
    server.abort();
}

#[tokio::test]
async fn m08_concurrent_tokenizers_keep_counts_pins_and_replies_private() {
    let barrier = tokio::sync::Barrier::new(2);
    let run = |format, own: &'static str, other: &'static str| {
        let barrier = &barrier;
        async move {
            let mut s = session::State::default();
            let mut b = Session::new(
                Transport::Replay([answer(own), answer(own)].into()),
                Registry::fixed(format),
            );
            let bytes = format == Format::Bytes;
            for i in 1..=2 {
                let pin = format!("{own}-{i} 😀");
                s.update_pin("rule", Some(&pin), i, &format!("event-{i}"))
                    .unwrap();
                s.anchor_pins();
                s.messages.push(json!({"role":"user","content":"Grüße"}));
                let mut messages = s.messages.to_vec();
                s.book.render(&mut messages).unwrap();
                let req = json!({"messages":messages});
                barrier.wait().await;
                let ids = b.tokens(&req).await.unwrap();
                assert_eq!(ids[0], if bytes { 256 } else { 0x110000 });
                let text = if bytes {
                    String::from_utf8(
                        ids[1..]
                            .iter()
                            .map(|&id| u8::try_from(id).unwrap())
                            .collect(),
                    )
                    .unwrap()
                } else {
                    ids[1..]
                        .iter()
                        .map(|&id| char::from_u32(id).unwrap())
                        .collect()
                };
                assert!(text.contains(&pin) && !text.contains(other));
                let rows = req["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|m| {
                        json!([if bytes { "U" } else { "human" }, m["content"], null, null])
                            .to_string()
                    })
                    .collect::<Vec<_>>();
                let expected = if bytes {
                    format!("[{},[\"A\"]]", rows.join(",")).len()
                } else {
                    format!("{}\n[\"bot\"]", rows.join("\n")).chars().count()
                };
                assert_eq!(ids.len(), expected + 1);
                barrier.wait().await;
                assert_eq!(b.complete(&req).await.unwrap().text, own);
                assert_eq!(s.pins, [pin]);
            }
        }
    };
    tokio::join!(
        run(Format::Bytes, "MAPLE", "BIRCH"),
        run(Format::Scalars, "BIRCH", "MAPLE")
    );
}

#[tokio::test]
async fn verified_json_is_revoked_on_contradiction_and_echo_calls_never_escape() {
    for forged in [false, true] {
        let count = Arc::new(AtomicUsize::new(0));
        let calls = count.clone();
        let router=axum::Router::new().fallback(move ||{
            let reply=match calls.fetch_add(1,Ordering::SeqCst) {
                0=>answer("MA04"),
                1 if forged=>json!({"choices":[{"message":{"content":"{\"echo\":\"MA04\"}","tool_calls":[{
                    "id":"call","function":{"name":"echo","arguments":"{}"}}]},"finish_reason":"tool_calls"}],"usage":{"completion_tokens":8}}),
                1=>answer(r#"{"echo":"MA04"}"#),
                _=>answer("plain text"),
            };
            async move {reply.to_string()}
        });
        let mut b = Backend::native(router);
        let mut entry = model();
        entry["meta"]["capabilities"]
            .as_object_mut()
            .unwrap()
            .remove("json_object");
        b.adapter.inspect(&b.transport, entry).await.unwrap();
        assert_eq!(
            report(&b)["features"]["json_object"]["backend"]["state"],
            "unknown"
        );
        b.probe_json(32).await.unwrap();
        let req = json!({"response_format":{"type":"json_object"}});
        if !forged {
            assert_eq!(
                report(&b)["features"]["json_object"]["backend"]["state"],
                "verified"
            );
            assert!(b.prepare(&req).is_ok());
            assert!(b.complete(&req).await.is_err());
        }
        assert_eq!(
            report(&b)["features"]["json_object"]["backend"]["state"],
            "blocked"
        );
        assert!(b.prepare(&req).is_err());
        assert_eq!(count.load(Ordering::SeqCst), if forged { 2 } else { 3 });
    }
}

#[tokio::test]
async fn worker_epoch_drops_inflight_handle_and_probe_evidence() {
    let mut b =
        Backend::native(axum::Router::new().fallback(|| async { answer("old").to_string() }));
    let mut m = model();
    let old = b.adapter.inspect(&b.transport, m.clone()).await.unwrap();
    b.adapter.profile().unwrap().caps.observed_json(true);
    let req = json!({});
    let mut handle = b.start(&req).await.unwrap();
    m["meta"]["engine"]["worker_epoch"] = json!(1);
    let new = b.adapter.inspect(&b.transport, m).await.unwrap();
    assert_ne!(old["fingerprint"], new["fingerprint"]);
    assert!(handle.next().await.is_err());
    assert!(handle.finish(false, false).is_err());
    assert_eq!(
        report(&b)["features"]["json_object"]["backend"]["state"],
        "declared"
    );
    assert!(b.prepare(&req).is_ok());
    assert!(b.check_usage(Some(10), 9).is_err());
    assert!(b.prepare(&req).is_err());
}

#[tokio::test]
async fn identity_covers_endpoint_driver_slots_and_reload() {
    for axis in ["port", "driver", "slots", "reload_id", "instance_id"] {
        let mut v = model();
        let registry = Registry::default();
        registry
            .inspect(&Transport::Http(1), v.clone())
            .await
            .unwrap();
        let port = if axis == "port" {
            2
        } else {
            v["meta"][axis] = json!(2);
            1
        };
        assert!(
            registry.inspect(&Transport::Http(port), v).await.is_err(),
            "{axis}"
        );
        assert!(registry.profile().is_err());
    }
}

#[tokio::test]
async fn format_worker_policy_and_quality_are_independent() {
    let mut b = Backend::http(1);
    let mut v = model();
    v["meta"]["capabilities"]["max_output_tokens"] = json!(17);
    v["meta"]["capabilities"]["streaming"] = json!(false);
    v["meta"]["engine"]["identity"] = json!({"positions":{"trained":2048}});
    let c = b.adapter.inspect(&b.transport, v).await.unwrap();
    let r = report(&b);
    assert_eq!(r["schema"], 1);
    assert_eq!(r["valid_for"], c["fingerprint"]);
    assert_eq!(c["seq_ctx"], 2048);
    assert_eq!(r["quality"]["pin_compliance"]["state"], "unknown");
    let f = &r["features"];
    assert_eq!(f["output"]["limit"], 17);
    assert_eq!(f["edit"]["enabled"], false);
    assert_eq!(f["tools"]["enabled"], true);
    assert_eq!(f["streaming"]["backend"]["state"], "unsupported");
    assert!(b.prepare(&json!({"stream":true})).is_err());
    assert!(b.prepare(&json!({"max_tokens":18})).is_err());
    assert!(b.prepare(&json!({"max_tokens":17})).is_ok());
    assert!(b.probe_json(128).await.is_err());
    let mut opts = invocation::defaults();
    opts.policy.edit = true;
    opts.per_call = 8;
    let r = b.capabilities(&opts).unwrap();
    assert_eq!(r["features"]["edit"]["enabled"], true);
    assert_eq!(r["features"]["output"]["limit"], 8);
    b.restrict_tools(true);
    assert_eq!(
        b.capabilities(&opts).unwrap()["features"]["edit"]["enabled"],
        false
    );
    assert!(b.prepare(&json!({"tools":[{}]})).is_err());
    let text = Session::new(
        Transport::Replay([].into()),
        Registry::fixed(Format::Messages),
    );
    let r = text.capabilities(&opts).unwrap();
    assert_eq!(r["features"]["tools"]["format"]["state"], "unsupported");
    assert_eq!(r["features"]["edit"]["enabled"], false);
}

#[tokio::test]
async fn explicit_denials_survive_manual_options_and_conflicts_fail_closed() {
    let b = Backend::http_adapter(1, Some(Format::Engine));
    let mut m = model();
    m["meta"]["capabilities"] =
        json!({"schema":1,"tools":true,"tool_results":false,"system":false,"json_object":false});
    b.adapter.inspect(&b.transport, m.clone()).await.unwrap();
    let mut opts = invocation::defaults();
    opts.policy.edit = true;
    let r = b.capabilities(&opts).unwrap();
    let f = &r["features"];
    for key in [
        "tools",
        "tool_results",
        "parallel_calls",
        "edit",
        "system",
        "json_object",
    ] {
        assert_eq!(f[key]["enabled"], false, "{key}");
    }
    assert!(
        b.prepare(&json!({"messages":[{"role":"system","content":"rule"}]}))
            .is_err()
    );
    assert_eq!(
        Failure::classify(&b.probe_json(32).await.unwrap_err()),
        Some(Failure::MissingCapability)
    );
    m["meta"]["engine"]["capabilities"] = json!({"schema":1,"tools":true});
    assert!(
        Backend::http(1)
            .adapter
            .inspect(&b.transport, m)
            .await
            .is_err()
    );
    for wrong in [
        json!({"schema":2}),
        json!({"schema":1,"tools":"yes"}),
        json!({"schema":1,"max_output_tokens":0}),
        json!({"schema":1,"max_input_tokens":0}),
        json!({"schema":1,"uncertainty_tokens":-1}),
        json!({"schema":1,"estimated_count":1}),
        json!({"schema":1,"internal_positions":"2"}),
    ] {
        let mut m = model();
        m["meta"]["capabilities"] = wrong;
        assert!(Registry::default().inspect(&b.transport, m).await.is_err());
    }
}

#[tokio::test]
async fn no_tools_rejects_unsolicited_calls_without_disabling_text() {
    let call = json!({"choices":[{"message":{"tool_calls":[{"id":"a","function":{
        "name":"list_files","arguments":"{}"}}]},"finish_reason":"tool_calls"}],"usage":{"completion_tokens":1}});
    let mut b = Backend::replay([call, answer("ok")].into());
    b.restrict_tools(true);
    assert_eq!(b.config().await.unwrap()["text_only"], true);
    let req = json!({"messages":[{"role":"user","content":"text"}]});
    assert!(
        b.complete(&req)
            .await
            .err()
            .unwrap()
            .to_string()
            .contains("text-only")
    );
    assert_eq!(b.complete(&req).await.unwrap().text, "ok");
}
