use super::*;

#[tokio::test]
async fn m05_unknown_name_and_context_do_not_establish_a_chat_format() {
    let model = json!({"id":"qwen-27b-lookalike","meta":{"engine":{"seq_ctx":4096}}});
    let router =
        axum::Router::new().fallback(move |uri: axum::http::Uri, bytes: axum::body::Bytes| {
            assert_eq!(uri.path(), "/v1/models");
            assert!(bytes.is_empty());
            let model = model.clone();
            async move { json!({"data":[model]}).to_string() }
        });
    let mut b = Backend::native(router);
    let error = b
        .config()
        .await
        .expect_err("unverified chat format accepted");
    assert!(error.to_string().contains("chat format"));
    assert!(b.preview(&turn()).await.is_err());
    assert!(b.complete(&turn()).await.is_err());
}

fn turn() -> Value {
    serde_json::from_str(include_str!("../../tests/ma03/turn.json")).unwrap()
}

fn model() -> Value {
    json!({"id":"local-alias","owned_by":"amd-engine","meta":{"engine":{
        "profile":"Qwen4-35B-A3B UD-IQ4_XS","seq_ctx":32768,
        "ngram":{"primary_sha256":registry::PRIMARY,"payload_sha256":"table"},
        "identity":{"tokenizer":"v1","special":{"add_bos":false},"template":"a"}
    }}})
}

async fn inspect(model: Value) -> Value {
    Registry::default()
        .inspect(&Transport::Http(0), model)
        .await
        .unwrap()
}

#[tokio::test]
async fn m01_same_alias_different_weights_cannot_inherit_state() {
    let registry = Registry::default();
    let transport = Transport::Http(0);
    let mut entry = model();
    let old = registry.inspect(&transport, entry.clone()).await.unwrap();
    let mut prefix = Prefix::default();
    assert!(prefix.enabled(&old).is_some());
    entry["meta"]["engine"]["ngram"]["primary_sha256"] = json!("a".repeat(64));
    let err = registry
        .inspect(&transport, entry.clone())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("identity changed"));
    assert!(registry.profile().is_err());
    let fresh = inspect(entry).await;
    assert_ne!(old["fingerprint"], fresh["fingerprint"]);
    assert!(prefix.enabled(&fresh).is_none());
}

#[tokio::test]
async fn m02_tokenizer_and_special_changes_reencode_the_whole_prefix() {
    let mut cache = Prefix::default();
    let mut previous = Value::Null;
    let mut entry = model();
    for (field, change, token) in [
        ("tokenizer", json!("v1"), 1),
        ("tokenizer", json!("v2"), 2),
        ("special", json!({"pad":7}), 3),
        ("template", json!("new"), 4),
    ] {
        entry["meta"]["engine"]["identity"][field] = change;
        let config = inspect(entry.clone()).await;
        assert_ne!(previous, config["fingerprint"]);
        previous = config["fingerprint"].clone();
        let router = axum::Router::new().fallback(move |bytes: axum::body::Bytes| {
            let v: Value = serde_json::from_slice(&bytes).unwrap();
            async move {
                if v["content"].is_string() {
                    assert!(v["content"].as_str().unwrap().starts_with("long"));
                    json!({"tokens":[token,248045,token]}).to_string()
                } else {
                    json!({"prompt":format!("long{}<|im_start|>assistant",".".repeat(4096))})
                        .to_string()
                }
            }
        });
        let b = Backend::fixture(router);
        let ids = b.token_ids(&turn(), cache.enabled(&config)).await.unwrap();
        assert_eq!(ids, [token, 248045, token]);
    }
}

#[tokio::test]
async fn m03_local_role_and_token_goldens_reject_an_extra_bos() {
    let req = turn();
    let reply = json!({"choices":[{"message":{"content":"done"},"finish_reason":"stop"}],
        "usage":{"completion_tokens":1}});
    for (format, n, stop, digest) in [
        (
            Format::fixture("fixture-bytes-v1"),
            726,
            257,
            "0f5e674d48bdaf34441c8e089d515b46881242227034250d01fe1a308c116ef1",
        ),
        (
            Format::fixture("fixture-scalars-v1"),
            758,
            0x110001,
            "5ff8b150378c1043d8ae86284c2a36089bf12dd9316b914719c193d61d459d47",
        ),
    ] {
        let mut b = Session::new(
            Transport::Replay([reply.clone()].into()),
            Registry::fixed(format),
        );
        let ids = b.tokens(&req).await.unwrap();
        assert_eq!(ids.len(), n);
        assert_eq!(hash(serde_json::to_vec(&ids).unwrap()), digest);
        let mut body = b.prepare(&req).unwrap().body.into_owned();
        assert_eq!(body["stop"], json!([stop]));
        assert!(body.get("messages").is_none());
        body["input_ids"]
            .as_array_mut()
            .unwrap()
            .insert(0, json!(ids[0]));
        assert!(fixtures::tokens(format, &body).is_err());
        assert_eq!(b.complete(&req).await.unwrap().text, "done");
    }
    let mut v = model();
    let key = inspect(v.clone()).await;
    v["meta"]["engine"]["identity"]["special"]["add_bos"] = json!(true);
    assert_ne!(key["fingerprint"], inspect(v).await["fingerprint"]);
}

fn answer() -> Value {
    json!({"choices":[{"message":{"content":"yes"},"finish_reason":"stop"}],
           "usage":{"completion_tokens":1}})
}

#[tokio::test]
async fn m04_server_owns_rendering_and_tool_roles_are_preserved() {
    use std::sync::{Arc, Mutex};
    let sent = Arc::new(Mutex::new(Vec::new()));
    let log = sent.clone();
    let router =
        axum::Router::new().fallback(move |uri: axum::http::Uri, bytes: axum::body::Bytes| {
            let log = log.clone();
            async move {
                let req: Value = serde_json::from_slice(&bytes).unwrap_or_default();
                log.lock().unwrap().push(uri.path().to_owned());
                match uri.path() {
                    "/v1/models" => json!({"data":[model()]}),
                    "/apply-template" | "/v1/chat/completions" => {
                        assert_eq!(req["model"], "local-alias");
                        assert_eq!(req["messages"], turn()["messages"]);
                        assert_eq!(req["tools"], turn()["tools"]);
                        assert!(req.get("prompt").is_none());
                        if uri.path() == "/apply-template" {
                            json!({"prompt":"<bos>one frame"})
                        } else {
                            answer()
                        }
                    }
                    "/tokenize" => {
                        assert_eq!(req["content"], "<bos>one frame");
                        assert_eq!(req["add_special"], false);
                        json!({"tokens":[101,200,201]})
                    }
                    _ => panic!(),
                }
                .to_string()
            }
        });
    let mut b = Backend::native(router);
    let mut req = turn();
    req["model"] = json!(chat_model(&b.config().await.unwrap()));
    assert_eq!(b.tokens(&req).await.unwrap(), [101, 200, 201]);
    assert_eq!(b.complete(&req).await.unwrap().text, "yes");
    for key in ["prompt", "input_ids", "chat_template", "segments"] {
        let mut bad = req.clone();
        bad[key] = json!("already rendered");
        assert!(b.preview(&bad).await.is_err());
        assert!(b.complete(&bad).await.is_err());
    }
    assert_eq!(
        *sent.lock().unwrap(),
        [
            "/v1/models",
            "/apply-template",
            "/tokenize",
            "/v1/chat/completions"
        ]
    );
}

#[tokio::test]
async fn native_tokenization_requires_advertisement_and_preserves_explicit_options() -> Result<()> {
    let mut entry = model();
    let mut req = turn();
    req["chat_template_kwargs"] = json!({"enable_thinking":false});
    let mut b = Backend::native(
        axum::Router::new()
            .fallback(|| async { json!({"prompt":"incomplete preview"}).to_string() }),
    );
    entry["meta"]["engine"]["capabilities"] = json!({"schema":1,"native_qwen4":true});
    b.adapter.inspect(&b.transport, entry.clone()).await?;
    assert_eq!(
        b.prepare(&req)?.body["chat_template_kwargs"],
        json!({"enable_thinking":false,"native_qwen4":true})
    );
    assert!(b.preview(&req).await.is_err());
    for mode in [Render::Legacy, Render::Shadow] {
        b.set_rendering(mode);
        assert_eq!(*b.prepare(&req)?.body, req);
    }
    b.set_rendering(Render::Adapter);
    req["chat_template_kwargs"]["native_qwen4"] = json!(false);
    assert_eq!(*b.prepare(&req)?.body, req);
    entry["meta"]["engine"]["capabilities"]["native_qwen4"] = json!(false);
    assert!(b.adapter.inspect(&b.transport, entry).await.is_err());
    Ok(())
}

#[tokio::test]
async fn explicit_adapter_and_conflicting_metadata_fail_closed() {
    let b = Backend::http_adapter(0, Some("messages".parse().unwrap()));
    let mut v = model();
    assert!(b.adapter.inspect(&b.transport, v.clone()).await.is_err());
    v["meta"]["chat_protocol"] = json!("messages-v1");
    assert!(Registry::default().inspect(&b.transport, v).await.is_err());
}

#[tokio::test]
async fn messages_preserve_text_and_reject_tool_history_images_and_unsolicited_calls() {
    let response = json!({"choices":[{"message":{"tool_calls":[{"id":"a","function":{
        "name":"left","arguments":"{}"}}]},"finish_reason":"tool_calls"}],"usage":{"completion_tokens":1}});
    let mut b = Session::new(
        Transport::Replay([response].into()),
        Registry::fixed(Format::Messages),
    );
    let mut req = turn();
    assert!(b.prepare(&req).is_err());
    req.as_object_mut().unwrap().remove("tools");
    assert!(b.prepare(&req).is_err());
    req["messages"].as_array_mut().unwrap().truncate(4);
    req["metadata"] = json!({"request_id":"private"});
    let input = b.prepare(&req).unwrap();
    assert_eq!(
        *input.body,
        json!({"model":"amd-engine","messages":req["messages"]})
    );
    let error = b.complete(&req).await.err().unwrap();
    assert!(error.to_string().contains("text-only"));
    for _ in 0..2 {
        req["messages"][3]["content"]
            .as_array_mut()
            .unwrap()
            .push(json!({"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}}));
    }
    assert!(b.prepare(&req).is_err());
    assert_eq!(
        Backend::replay([].into())
            .prepare(&req)
            .unwrap()
            .body
            .as_ref(),
        &req
    );
}

#[tokio::test]
async fn metadata_selection_checks_roles_once_and_never_sends_private_text_on_failure() {
    use std::sync::{Arc, Mutex};
    for collapse in [false, true] {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let log = sent.clone();
        let router =
            axum::Router::new().fallback(move |uri: axum::http::Uri, body: axum::body::Bytes| {
                let log = log.clone();
                async move {
                    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
                    let mut entries = log.lock().unwrap();
                    entries.push((uri.path().to_string(), v.clone()));
                    match uri.path() {
                        "/v1/models" => {
                            json!({"data":[{"id":"unknown","created":entries.len(),"meta":{
                        "n_ctx":4096,"chat_protocol":"messages-v1"}}]})
                        }
                        "/apply-template" => {
                            let actual = v["messages"][0]["role"].as_str().unwrap();
                            let role = if collapse { "user" } else { actual };
                            json!({"prompt":format!("{role} sys_83dd user ask_93be")})
                        }
                        "/tokenize" => json!({"tokens":[29,42,99]}),
                        "/v1/chat/completions" => answer(),
                        _ => panic!(),
                    }
                    .to_string()
                }
            });
        let mut b = Backend::native(router);
        let req = json!({"messages":[{"role":"user","content":"private"}]});
        if collapse {
            assert!(
                b.config()
                    .await
                    .unwrap_err()
                    .to_string()
                    .contains("system and user")
            );
            assert!(b.complete(&req).await.is_err());
            assert!(b.preview(&req).await.is_err());
            assert!(!format!("{:?}", sent.lock().unwrap()).contains("private"));
        } else {
            let config = b.config().await.unwrap();
            assert_eq!(config["text_only"], true);
            assert_eq!(config, b.clone().config().await.unwrap());
            assert_eq!(b.complete(&req).await.unwrap().text, "yes");
            let entries = sent.lock().unwrap();
            assert_eq!(entries.len(), 6);
            assert_eq!(
                entries[5].1,
                json!({"model":"unknown","messages":req["messages"]})
            );
        }
    }
}

#[tokio::test]
async fn each_revision_axis_is_part_of_the_binding() {
    let v = model();
    let original = inspect(v.clone()).await;
    for key in [
        "quantization",
        "positions",
        "adapter_weights",
        "projector",
        "backend",
    ] {
        let mut changed = v.clone();
        changed["meta"]["engine"]["identity"][key] = json!("changed");
        assert_ne!(
            original["fingerprint"],
            inspect(changed).await["fingerprint"],
            "{key}"
        );
    }
    for key in ["seq_ctx", "kv", "sampling", "binary_mtime"] {
        let mut changed = v.clone();
        changed["meta"]["engine"][key] = json!(1024);
        assert_ne!(
            original["fingerprint"],
            inspect(changed).await["fingerprint"],
            "{key}"
        );
    }
}

#[tokio::test]
async fn local_adapters_keep_two_image_parts_in_order() {
    let mut req = turn();
    let parts = req["messages"][3]["content"].as_array_mut().unwrap();
    for data in ["first", "second"] {
        parts.push(json!({"type":"image_url","image_url":{"url":data}}));
    }
    for format in [Format::Bytes, Format::Scalars] {
        let b = Session::new(Transport::Replay([].into()), Registry::fixed(format));
        let ids = b.tokens(&req).await.unwrap();
        let body = if format == Format::Bytes {
            String::from_utf8(ids[1..].iter().map(|&id| id as u8).collect()).unwrap()
        } else {
            ids[1..]
                .iter()
                .map(|&id| char::from_u32(id).unwrap())
                .collect()
        };
        assert_eq!(body.matches("image_url").count(), 4);
        assert!(body.find("first").unwrap() < body.find("second").unwrap());
    }
}
