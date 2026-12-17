//! Deterministic reference machine for admission and late completions.
//! A new episode freshly binds a session; no application state crosses episodes.
use super::*;

async fn episode(format: Format, port: Option<u16>, steps: &[u8]) -> Result<()> {
    let bind = || match port {
        Some(p) => Backend::http(p),
        None => {
            let window = if format == Format::Engine {
                131072
            } else {
                4096
            };
            Session::new(
                Transport::Replay([].into()),
                Registry::recording(format, &json!({"seq_ctx":window,"seqs":1})),
            )
        }
    };
    let mut b = bind();
    if port.is_some() {
        b.config().await?;
    }
    let text = json!({"messages":[{"role":"user","content":"ö🦀"}]});
    let tool = json!({"messages":[{"role":"tool","content":"done","tool_call_id":"x"}]});
    let mut bound = true;
    let mut restricted = false;
    let mut pending = None;
    let mut valid = false;
    let mut branch = b.clone();
    for op in steps {
        match op {
            0 => {
                b.adapter.revoke();
                bound = false;
                valid = false;
            }
            1 => {
                b.adapter.revoke();
                b = bind();
                if port.is_some() {
                    b.config().await?;
                }
                branch = b.clone();
                bound = true;
                valid = false;
                restricted = false;
            }
            2 => {
                restricted = !restricted;
                b.restrict_tools(restricted);
            }
            3 | 4 => {
                let d = b.adapter.decoder(None, &text);
                ensure!(d.is_ok() == bound, "start");
                pending = d.ok();
                valid = bound;
            }
            5 => {
                if let Some(mut d) = pending.take() {
                    d.fail();
                    ensure!(d.finish(false, false, false).is_err(), "cancel");
                }
            }
            6..=8 => {
                if let Some(mut d) = pending.take() {
                    let body = br#"{"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}],"usage":{"completion_tokens":1}}"#;
                    let len = if *op == 6 { 15 } else { body.len() };
                    let r = d
                        .push(&body[..len], false, 1)
                        .and_then(|_| d.finish(false, false, false));
                    ensure!(r.is_ok() == (valid && *op != 6), "late or malformed reply");
                    if let Ok(reply) = r {
                        ensure!(reply.text == "ok" && reply.calls.is_empty(), "reply");
                    }
                }
            }
            9 => {
                ensure!(
                    b.prepare(&json!({"prompt":"forged"})).is_err(),
                    "double rendering"
                );
            }
            10 if port.is_some() && bound => {
                let bad = json!({"messages":[{"role":"user","content":"bad"}]});
                ensure!(b.complete(&bad).await.is_err(), "broken HTTP response");
                ensure!(b.complete(&text).await?.text == "ok", "recovery");
            }
            _ => {
                if let Ok(input) = b.prepare(&text) {
                    if format == Format::Scalars {
                        ensure!(
                            input.body["input_ids"][0] == 0x110000
                                && input.body["stop"] == json!([0x110001]),
                            "scalar protocol"
                        );
                    } else {
                        ensure!(input.body["messages"] == text["messages"], "role");
                    }
                }
            }
        }
        ensure!(b.prepare(&text).is_ok() == bound, "text admission");
        ensure!(branch.prepare(&text).is_ok() == bound, "stale branch");
        ensure!(
            b.prepare(&tool).is_ok() == (bound && !restricted && format != Format::Messages),
            "tool admission"
        );
    }
    Ok(())
}

#[tokio::test]
async fn ma12_profile_transitions() -> Result<()> {
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = socket.local_addr()?.port();
    let router = axum::Router::new().fallback(|uri: axum::http::Uri, body: axum::body::Bytes| async move {
        if uri.path() == "/v1/models" {
            return json!({"data":[{"id":"local","meta":{"chat_protocol":"amd-engine-chat-v1","engine":{"seq_ctx":4096,"seqs":1}}}]}).to_string();
        }
        assert_eq!(uri.path(), "/v1/chat/completions");
        let req: Value = serde_json::from_slice(&body).unwrap();
        if req["messages"][0]["content"] == "bad" {
            return "{".to_owned();
        }
        json!({"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}],"usage":{"completion_tokens":1}}).to_string()
    });
    let server = tokio::spawn(async move { axum::serve(socket, router).await.unwrap() });
    for (name, format, endpoint, seed) in [
        ("R1", Format::Engine, None, 2701u64),
        ("R2", Format::Scalars, None, 2702),
        ("R3", Format::Messages, None, 2703),
        ("F", Format::Engine, Some(port), 2704),
    ] {
        let start = std::time::Instant::now();
        let mut rng = seed;
        for _ in 0..250 {
            let mut steps = vec![];
            for _ in 0..40 {
                rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
                steps.push(((rng >> 32) % 12) as u8);
            }
            if let Err(e) = episode(format, endpoint, &steps).await {
                let mut i = 0;
                while i < steps.len() {
                    let mut shorter = steps.clone();
                    shorter.remove(i);
                    if episode(format, endpoint, &shorter)
                        .await
                        .is_err_and(|x| x.to_string() == e.to_string())
                    {
                        steps = shorter;
                        i = 0;
                    } else {
                        i += 1;
                    }
                }
                anyhow::bail!("{name} seed={seed} minimal={steps:?}: {e:#}");
            }
        }
        println!(
            "{}",
            json!({"profile":name,"seed":seed,"transitions":10000,"wall_ms":start.elapsed().as_millis()})
        );
    }
    server.abort();
    Ok(())
}
