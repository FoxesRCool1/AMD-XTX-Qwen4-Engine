//! Model-free contract fixtures shared by the two public adapters.
use super::*;
#[path = "contracts/usage.rs"]
mod usage;

const CHAT: &str = "/v1/chat/completions";
const MESSAGES: &str = "/v1/messages";

async fn post(r: &Rig, path: &str, body: Value) -> (StatusCode, axum::http::HeaderMap, String) {
    let resp = r
        .router
        .clone()
        .oneshot(
            Request::post(path)
                .header("content-type", "application/json")
                .header("x-request-id", "untrusted")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let (parts, body) = resp.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (
        parts.status,
        parts.headers,
        String::from_utf8(bytes.to_vec()).unwrap(),
    )
}

fn frames(raw: &str) -> Vec<Value> {
    raw.lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .filter(|s| *s != "[DONE]")
        .map(|s| serde_json::from_str(s).unwrap())
        .collect()
}

async fn answer(r: &Rig, path: &str, mut req: Value, stream: bool) -> Vec<Value> {
    req["stream"] = json!(stream);
    let (status, _, raw) = post(r, path, req).await;
    assert_eq!(status, 200, "{raw}");
    if !stream {
        return vec![serde_json::from_str(&raw).unwrap()];
    }
    let rows = frames(&raw);
    if path == CHAT {
        assert!(raw.ends_with("data: [DONE]\n\n"));
        assert_eq!(raw.matches("data: [DONE]").count(), 1);
    } else {
        assert_eq!(rows.first().unwrap()["type"], "message_start");
        assert_eq!(rows.last().unwrap()["type"], "message_stop");
        assert_eq!(
            rows.iter().filter(|v| v["type"] == "message_delta").count(),
            1
        );
    }
    rows
}

#[tokio::test]
async fn unicode_and_thinking_across_worker_groups() {
    let r = transport("ä🚀</think>ok \"雪\"");
    for n in [1, 2, 3, 7, 32] {
        r.script.lock().unwrap().round = n;
        for path in [CHAT, MESSAGES] {
            let req = json!({"messages":user("hi")});
            let whole = answer(&r, path, req.clone(), false).await.remove(0);
            let rows = answer(&r, path, req, true).await;
            let (msg, delta, thought, text) = if path == CHAT {
                (
                    &whole["choices"][0]["message"],
                    "/choices/0/delta",
                    "reasoning_content",
                    "content",
                )
            } else {
                (&whole["content"], "/delta", "thinking", "text")
            };
            for (i, key, want) in [(0, thought, "ä🚀"), (1, text, "ok \"雪\"")] {
                let field = if path == CHAT {
                    &msg[key]
                } else {
                    &msg[i][key]
                };
                assert_eq!(field, want);
                let joined: String = rows
                    .iter()
                    .filter_map(|v| v.pointer(delta)?.get(key)?.as_str())
                    .collect();
                assert_eq!(joined, want);
            }
        }
    }
}

#[tokio::test]
async fn matched_sequence_is_not_an_eos_or_a_limit() {
    for (reply, stop, want, reason, max) in [
        (
            "okEND_OF_TASKrest",
            Some("END_OF_TASK"),
            "ok",
            "stop_sequence",
            64,
        ),
        ("ok🚀ärest", Some("🚀ä"), "ok", "stop_sequence", 64),
        ("okEND_", None, "okEND_", "end_turn", 64),
        ("okEND_", None, "ok", "max_tokens", 2),
        ("okabcd", Some("ab"), "ok", "stop_sequence", 64),
    ] {
        let r = transport(reply);
        r.script.lock().unwrap().round = 6;
        for stream in [false, true] {
            for path in [CHAT, MESSAGES] {
                let key = if path == CHAT {
                    "stop"
                } else {
                    "stop_sequences"
                };
                let req = json!({"messages":user("hi"),"reasoning_effort":"off","max_tokens":max,
                              key:["unused","END_OF_TASK","🚀ä","abcd","ab"]});
                let rows = answer(&r, path, req, stream).await;
                if path == CHAT {
                    let end = if max == 2 { "length" } else { "stop" };
                    assert_eq!(rows.last().unwrap()["choices"][0]["finish_reason"], end);
                    assert!(rows.iter().all(|v| v.get("stop_sequence").is_none()));
                    let field = if stream { "delta" } else { "message" };
                    let text: String = rows
                        .iter()
                        .filter_map(|v| v["choices"][0][field]["content"].as_str())
                        .collect();
                    assert_eq!(text, want);
                } else {
                    let last = if stream {
                        &rows[rows.len() - 2]["delta"]
                    } else {
                        &rows[0]
                    };
                    assert_eq!(last["stop_reason"], reason, "{rows:?}");
                    assert_eq!(last.get("stop_sequence"), Some(&json!(stop)));
                    let text: String = rows
                        .iter()
                        .filter_map(|v| {
                            if stream {
                                v["delta"]["text"].as_str()
                            } else {
                                v["content"][0]["text"].as_str()
                            }
                        })
                        .collect();
                    assert_eq!(text, want);
                }
            }
        }
    }
}

async fn reject(r: &Rig, path: &str, body: Value, field: &str) {
    let before = r.script.lock().unwrap().prompts.len();
    let (status, _, raw) = post(r, path, body).await;
    assert_eq!(status, 400, "{path} {field} {raw}");
    let v: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(v["error"]["type"], "invalid_request_error");
    assert!(
        v["error"]["message"].as_str().unwrap().contains(field),
        "{field}: {v}"
    );
    assert_eq!(r.script.lock().unwrap().prompts.len(), before);
}

fn history() -> Value {
    json!({"messages":[{"role":"user","content":"check"},
        {"role":"assistant","content":[
            {"type":"tool_use","id":"a","name":"read","input":{}},
            {"type":"tool_use","id":"b","name":"read","input":{}}]},
        {"role":"user","content":[
            {"type":"tool_result","tool_use_id":"b","content":"second"},
            {"type":"tool_result","tool_use_id":"a","content":"first","is_error":false}]}]})
}

#[tokio::test]
async fn errors_survive_rendering_and_counting() {
    let r = transport("ok");
    for native in [false, true] {
        for (error, text) in [(true, "first"), (false, "first"), (true, "")] {
            let mut req = history();
            req["chat_template_kwargs"] = json!({"native_qwen4":native});
            req["messages"][2]["content"][1]["content"] = json!(text);
            req["messages"][2]["content"][1]["is_error"] = json!(error);
            let (s, _, raw) = post(&r, "/v1/messages/count_tokens", req.clone()).await;
            assert_eq!(s, 200, "{raw}");
            answer(&r, MESSAGES, req, false).await;
            let ids = r.script.lock().unwrap().prompts.last().unwrap().clone();
            let rendered = String::from_utf8(r.app.tok.decode(&ids)).unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&raw).unwrap()["input_tokens"],
                ids.len()
            );
            assert_eq!(
                rendered.matches("[tool_error]").count(),
                usize::from(error),
                "{rendered}"
            );
            let marker = if error { "[tool_error]" } else { "first" };
            assert!(
                rendered.find(marker).unwrap() < rendered.find("second").unwrap(),
                "{rendered}"
            );
            if !native && !error {
                assert!(rendered.starts_with("checkfirstsecond"));
            }
        }
    }
}

#[tokio::test]
async fn meaningful_unknown_inputs_are_not_silently_removed() {
    let r = transport("ok");
    for (req, field) in [
        (
            json!({"system":[{"type":"file"}],"messages":user("hi")}),
            "system[0]",
        ),
        (
            json!({"messages":[{"role":"invalid","content":"hi"}]}),
            "messages[0].role",
        ),
        (
            json!({"messages":[{"role":"user","content":[{"type":"text","text":"ok"},{"type":"audio"}]}]}),
            "messages[0].content[1]",
        ),
        (
            json!({"messages":[{"role":"assistant","content":[{"type":"image"}]},{"role":"user","content":"hi"}]}),
            "messages[0].content[0]",
        ),
        (
            json!({"messages":[{"role":"user","content":[{"type":"tool_result","tool_use_id":"a","content":[{"type":"file"}]}]}]}),
            "content[0].content[0]",
        ),
    ] {
        for path in [MESSAGES, "/v1/messages/count_tokens"] {
            reject(&r, path, req.clone(), field).await;
        }
    }
    let mut req = history();
    req["messages"][2]["content"][0]["tool_use_id"] = json!("unknown");
    reject(&r, MESSAGES, req, "tool_use_id").await;
}

#[tokio::test]
async fn chat_rejects_bad_roles_and_block_paths() {
    let r = transport("ok");
    reject(
        &r,
        CHAT,
        json!({"messages":[{"role":"invalid","content":"ok"}]}),
        "messages[0].role",
    )
    .await;
    reject(
        &r,
        CHAT,
        json!({"messages":[{"role":"user","content":[{"type":"file"}]}]}),
        "messages[0].content[0]",
    )
    .await;
}

fn tools(path: &str) -> Value {
    let mut req = json!({"messages":user("hi"),"reasoning_effort":"off"});
    req["tools"] = if path == CHAT {
        json!([{"type":"function","function":{"name":"f","parameters":{"type":"object"}}}])
    } else {
        json!([{"name":"f","input_schema":{"type":"object"}}])
    };
    req
}

#[tokio::test]
async fn per_request_tool_limits_apply_before_the_second_id() {
    let first = "<tool_call><function=f><parameter=x>1</parameter></function></tool_call>";
    for path in [CHAT, MESSAGES] {
        for (choice, n) in [("single", 1), ("named", 1), ("none", 0), ("default", 2)] {
            let mut req = tools(path);
            match (path, choice) {
                (CHAT, "single") => req["parallel_tool_calls"] = json!(false),
                (CHAT, "named") => {
                    req["tool_choice"] = json!({"type":"function","function":{"name":"f"}})
                }
                (CHAT, "none") => req["tool_choice"] = json!("none"),
                (_, "single") => {
                    req["tool_choice"] = json!({"type":"auto","disable_parallel_tool_use":true})
                }
                (_, "named") => req["tool_choice"] = json!({"type":"tool","name":"f"}),
                (_, "none") => req["tool_choice"] = json!({"type":"none"}),
                _ => {}
            }
            let start = if choice == "named" {
                first.strip_prefix("<tool_call><function=f>").unwrap()
            } else {
                first
            };
            let r = transport(&format!("{start}{first}"));
            for size in [1, 512] {
                r.script.lock().unwrap().round = size;
                for stream in [false, true] {
                    let rows = answer(&r, path, req.clone(), stream).await;
                    let calls:Vec<_>=rows.iter().flat_map(|v|{
                        if path==CHAT{
                            v["choices"][0][if stream{"delta"}else{"message"}]["tool_calls"].as_array().cloned().unwrap_or_default()
                        }else if stream {vec![v["content_block"].clone()]}
                        else{v["content"].as_array().unwrap().clone()}
                    }).filter(|v|v["id"].is_string()).collect();
                    assert_eq!(calls.len(), n, "{choice}: {calls:?}");
                    for call in &calls {
                        assert_eq!(
                            if path == CHAT {
                                &call["function"]["name"]
                            } else {
                                &call["name"]
                            },
                            "f"
                        );
                    }
                    if n == 2 {
                        assert_ne!(calls[0]["id"], calls[1]["id"]);
                    }
                    if n > 0 {
                        let reason = match (path, stream) {
                            (CHAT, _) => &rows.last().unwrap()["choices"][0]["finish_reason"],
                            (_, true) => &rows[rows.len() - 2]["delta"]["stop_reason"],
                            _ => &rows[0]["stop_reason"],
                        };
                        assert_eq!(
                            reason,
                            if path == CHAT {
                                "tool_calls"
                            } else {
                                "tool_use"
                            }
                        );
                    }
                }
            }
        }
    }
}

#[tokio::test]
async fn malformed_model_call_cannot_finish_successfully() {
    for path in [MESSAGES, CHAT] {
        for raw in [
            "<tool_call><function=f><parameter=x>abc</tool_call>",
            "<tool_call><function=f><parameter=x>abc",
        ] {
            let r = transport(raw);
            let mut req = tools(path);
            req["stream"] = json!(true);
            let (s, _, out) = post(&r, path, req.clone()).await;
            assert_eq!(s, 200);
            let events = frames(&out);
            assert!(events.last().unwrap()["error"].is_object(), "{out}");
            assert!(!out.contains("message_stop") && !out.contains("[DONE]"));
            req["stream"] = json!(false);
            let (s, _, out) = post(&r, path, req).await;
            assert_eq!(s, 500, "{out}");
        }
    }
}

#[tokio::test]
async fn bad_client_arguments_rejected_before_render() {
    for arg in [
        json!("[]"),
        json!("bad"),
        json!(r#"{"a":"\q"}"#),
        json!("null"),
        json!("{"),
        Value::Null,
    ] {
        let req = json!({"messages":[{"role":"assistant","tool_calls":[{"id":"c","type":"function","function":{"name":"f","arguments":arg}}]},{"role":"tool","tool_call_id":"c","content":"ok"}]});
        reject(&transport("ok"), CHAT, req, "arguments").await;
    }
}

#[tokio::test]
async fn limits_inside_a_call_do_not_complete_arguments() {
    let raw = "<tool_call><function=f><parameter=x>123</parameter></function></tool_call>";
    for path in [CHAT, MESSAGES] {
        for single in [false, true] {
            let r = transport(raw);
            let mut req = tools(path);
            if single {
                if path == CHAT {
                    req["parallel_tool_calls"] = json!(false);
                } else {
                    req["tool_choice"] = json!({"type":"auto","disable_parallel_tool_use":true});
                }
            }
            for max in [30, r.app.tok.encode(raw, true).len() - 1] {
                req["max_tokens"] = json!(max);
                for stream in [false, true] {
                    let rows = answer(&r, path, req.clone(), stream).await;
                    let reason = match (path, stream) {
                        (CHAT, _) => &rows.last().unwrap()["choices"][0]["finish_reason"],
                        (_, true) => &rows[rows.len() - 2]["delta"]["stop_reason"],
                        _ => &rows[0]["stop_reason"],
                    };
                    assert_eq!(
                        reason,
                        if path == CHAT { "length" } else { "max_tokens" },
                        "{rows:?}"
                    );
                    let mut args = String::new();
                    for v in rows {
                        if path == CHAT {
                            let m = &v["choices"][0][if stream { "delta" } else { "message" }];
                            if !stream {
                                assert!(m["tool_calls"].is_null());
                            }
                            if let Some(calls) = m["tool_calls"].as_array() {
                                for c in calls {
                                    args += c["function"]["arguments"].as_str().unwrap();
                                }
                            }
                        } else {
                            if !stream {
                                assert_ne!(v["content"][0]["type"], "tool_use");
                            }
                            args += v["delta"]["partial_json"].as_str().unwrap_or("");
                        }
                    }
                    assert!(serde_json::from_str::<Value>(&args).is_err(), "{args}");
                }
            }
        }
    }
}

fn format_request(strict: bool) -> Value {
    json!({"messages":user("hi"),"reasoning_effort":"off","response_format":{"type":"json_schema",
        "json_schema":{"name":"integer","strict":strict,"schema":{"type":"object","properties":{"n":{"type":"integer"}},"required":["n"]}}}})
}
#[tokio::test]
async fn non_strict_extraction_is_best_effort() {
    for (reply, want) in [
        (r#"{"n":"oops"}"#, r#"{"n":"oops"}"#),
        ("[1]", "[1]"),
        ("bad", "bad"),
        ("{\"n\":", "{\"n\":"),
        ("before {}", "before {}"),
        ("```json\n{\"n\":1}\n```", "{\"n\":1}"),
        ("{} after", "{}"),
    ] {
        let r = transport(reply);
        for stream in [false, true] {
            let rows = answer(&r, CHAT, format_request(false), stream).await;
            let key = if stream { "delta" } else { "message" };
            let text: String = rows
                .iter()
                .filter_map(|v| v["choices"][0][key]["content"].as_str())
                .collect();
            assert_eq!(text, want);
        }
    }
}

#[tokio::test]
async fn strict_schema_must_not_return_wrong_type() {
    let r = transport(r#"{"n":"oops"}"#);
    reject(&r, CHAT, format_request(true), "strict").await;
    reject(&r, MESSAGES, format_request(true), "strict").await;
}

#[tokio::test]
async fn strict_messages_output_format_rejected() {
    let req = json!({"messages":user("hi"), "output_config":{"format":{"type":"json_schema","schema":{"type":"object"}}}});
    reject(&transport("ok"), MESSAGES, req, "output_config.format").await;
}

#[tokio::test]
async fn strict_chat_tool_rejected() {
    let mut req = tools(CHAT);
    req["tools"][0]["function"]["strict"] = json!(true);
    reject(&transport("ok"), CHAT, req, "strict").await;
}

#[tokio::test]
async fn strict_messages_tool_rejected() {
    let mut req = tools(MESSAGES);
    req["tools"][0]["strict"] = json!(true);
    reject(&transport("ok"), MESSAGES, req, "strict").await;
}

#[path = "contracts/diagnostics.rs"]
mod diagnostics;

#[path = "contracts/input.rs"]
mod input;
