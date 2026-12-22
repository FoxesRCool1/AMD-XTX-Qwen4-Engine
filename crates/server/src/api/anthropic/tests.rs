use super::stream::Events;
use super::*;

#[test]
fn request_conversion() {
    let req = json!({
        "system": [{"type": "text", "text": "x-anthropic-billing-header: cch=abc"},
                   {"type": "text", "text": "be short"}],
        "messages": [
            {"role": "user", "content": "hi"},
            {"role": "assistant", "content": [
                {"type": "thinking", "thinking": "hm"},
                {"type": "tool_use", "id": "t1", "name": "ls", "input": {"path": "."}}]},
            {"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": "a"}]},
                {"type": "text", "text": "go on"}]},
        ],
        "tools": [{"name": "ls", "description": "list", "input_schema": {"type": "object"}}],
        "tool_choice": {"type": "any"},
        "thinking": {"type": "enabled", "budget_tokens": 1024},
        "output_config": {"effort": "medium"},
    });
    let c = to_chat(&req).unwrap();
    let m = c["messages"].as_array().unwrap();
    assert_eq!(m[0], json!({"role": "system", "content": "be short"}));
    assert_eq!(m[2]["reasoning_content"], "hm");
    assert_eq!(
        m[2]["tool_calls"][0]["function"]["arguments"],
        "{\"path\":\".\"}"
    );
    assert_eq!(
        m[3],
        json!({"role": "tool", "tool_call_id": "t1", "content": "a"})
    );
    assert_eq!(m[4], json!({"role": "user", "content": "go on"}));
    assert_eq!(c["tools"][0]["function"]["name"], "ls");
    assert_eq!(c["tool_choice"], "required");
    assert_eq!(c["thinking_budget_tokens"], 1024);
    assert_eq!(c["reasoning_effort"], "high");
}

#[test]
fn thinking_off_sends_no_effort() {
    let req = json!({"messages": [], "thinking": {"type": "disabled"}, "output_config": {"effort": "high"}});
    let c = to_chat(&req).unwrap();
    assert_eq!(c["chat_template_kwargs"]["enable_thinking"], false);
    assert!(c.get("reasoning_effort").is_none());
}

#[test]
fn stream_with_a_tool_call() {
    let mut ev = Events::new(7);
    let mut out = Vec::new();
    for data in [
        r#"{"id":"chatcmpl-1","choices":[{"delta":{"role":"assistant","content":null}}]}"#,
        r#"{"id":"chatcmpl-1","choices":[{"delta":{"content":"ok"}}]}"#,
        r#"{"id":"chatcmpl-1","choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"ls","arguments":""}}]}}]}"#,
        r#"{"id":"chatcmpl-1","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{}"}}]}}]}"#,
        r#"{"id":"chatcmpl-1","choices":[{"delta":{},"finish_reason":"tool_calls"}],"timings":{"prompt_n":3,"cache_n":4,"predicted_n":9}}"#,
        "[DONE]",
    ] {
        out.extend(ev.feed(data));
    }
    let types: Vec<&str> = out.iter().map(|v| str_of(v, "type")).collect();
    assert_eq!(
        types,
        [
            "message_start",
            "content_block_start",
            "content_block_delta",
            "content_block_stop",
            "content_block_start",
            "content_block_delta",
            "content_block_stop",
            "message_delta",
            "message_stop"
        ]
    );
    assert_eq!(out[4]["content_block"]["name"], "ls");
    assert_eq!(out[7]["delta"]["stop_reason"], "tool_use");
    assert_eq!(out[7]["usage"]["cache_read_input_tokens"], 4);
}

#[test]
fn whole_answer() {
    let v = json!({"id": "chatcmpl-1", "choices": [{"finish_reason": "tool_calls", "message": {
        "content": null, "reasoning_content": "r",
        "tool_calls": [{"id": "c1", "function": {"name": "ls", "arguments": "{\"a\":1}"}}]}}],
        "usage": {"prompt_tokens": 10, "completion_tokens": 2, "prompt_tokens_details": {"cached_tokens": 4}}});
    let m = from_chat(&v).unwrap();
    assert_eq!(m["content"][1]["input"]["a"], 1);
    assert_eq!(m["stop_reason"], "tool_use");
    assert_eq!(m["usage"]["input_tokens"], 6);
}

#[test]
fn interleaved_streams_replace_provisional_usage_independently() {
    let mut cold = Events::new(123);
    let mut warm = Events::new(10_000);
    for (ev, id, n) in [(&mut cold, "a", 123), (&mut warm, "b", 10000)] {
        let begin =
            ev.feed(&json!({"id":id,"choices":[{"delta":{"role":"assistant"}}]}).to_string());
        assert_eq!(begin.len(), 1);
        assert_eq!(begin[0]["type"], "message_start");
        assert_eq!(
            begin[0]["message"]["usage"],
            json!({
                "input_tokens":n, "cache_read_input_tokens":0, "cache_creation_input_tokens":0, "output_tokens":0
            })
        );
    }
    for (ev, prompt, cache, out) in [(&mut warm, 2000, 8000, 21), (&mut cold, 123, 0, 7)] {
        assert!(
            ev.feed(
                &json!({"timings":{"prompt_n":prompt,"cache_n":cache,"predicted_n":out},
            "choices":[{"delta":{},"finish_reason":"stop"}]})
                .to_string()
            )
            .is_empty()
        );
    }
    for (ev, prompt, cache, out) in [(&mut cold, 123, 0, 7), (&mut warm, 2000, 8000, 21)] {
        let end = ev.feed("[DONE]");
        assert_eq!(end.len(), 2);
        assert_eq!(end[0]["type"], "message_delta");
        assert_eq!(
            end[0]["usage"],
            json!({"input_tokens":prompt,"cache_read_input_tokens":cache,"output_tokens":out})
        );
        assert_eq!(end[1]["type"], "message_stop");
    }
}

#[test]
fn missing_timings_error_and_disconnect_do_not_invent_final_input_counts() {
    let mut missing = Events::new(50);
    let mut failed = Events::new(51);
    let mut interrupted = Events::new(52);
    for ev in [&mut missing, &mut failed, &mut interrupted] {
        let rows = ev.feed(r#"{"id":"a","choices":[{"delta":{"content":"hi"}}]}"#);
        assert_eq!(rows[0]["type"], "message_start");
        assert!(
            rows.iter()
                .all(|e| e["type"] != "message_delta" && e["type"] != "message_stop")
        );
    }
    let errors = failed.feed(r#"{"error":{"message":"load failed"}}"#);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["type"], "error");
    let end = missing.feed("[DONE]");
    assert_eq!(end[1]["type"], "message_delta");
    assert_eq!(end[1]["usage"], json!({"output_tokens":0}));
    // A disconnected stream never receives [DONE].
    assert!(interrupted.feed("").is_empty());
}

#[tokio::test]
async fn arbitrary_sse_boundaries_preserve_unicode_and_partial_json() {
    use axum::body::Body;
    use futures_util::stream::iter;
    let input = concat!(
        ": ping\n\n\n",
        "data: {\"id\":\"chatcmpl-a\",\"choices\":[{\"delta\":{}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"ä🚀\\u00e4\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c\",\"function\":{\"name\":\"f\",\"arguments\":\"{\\\"x\\\":[\"}}]}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"1]}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n",
        "data: [DONE]\n\n"
    ).as_bytes();
    for split in 0..=input.len() {
        let chunks = [&input[..split], &input[split..]].map(Ok::<_, Infallible>);
        let response = stream::convert(Response::new(Body::from_stream(iter(chunks))));
        let bytes = axum::body::to_bytes(response.into_body(), 8192)
            .await
            .unwrap();
        let data: Vec<Value> = std::str::from_utf8(&bytes)
            .unwrap()
            .lines()
            .filter_map(|line| line.strip_prefix("data: "))
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        assert_eq!(data[0]["type"], "ping");
        assert_eq!(data[3]["delta"]["text"], "ä🚀ä");
        let args: String = data
            .iter()
            .filter_map(|v| v["delta"]["partial_json"].as_str())
            .collect();
        assert_eq!(args, r#"{"x":[1]}"#);
        assert_eq!(data.last().unwrap()["type"], "message_stop");
    }
}

#[test]
fn image_and_text_error_preserves_result_id_and_order() {
    let v = json!({"messages":[{"role":"user","content":[{"type":"tool_result","is_error":true,"tool_use_id":"id1","content":[
        {"type":"image","source":{"type":"base64","media_type":"image/png","data":"AAAA"}},
        {"type":"text","text":"missing"}]}]}]});
    let chat = to_chat(&v).unwrap();
    let m = &chat["messages"][0];
    assert_eq!(m["tool_call_id"], "id1");
    assert_eq!(m["content"][0]["text"], "[tool_error]");
    assert_eq!(
        m["content"][1]["image_url"]["url"],
        "data:image/png;base64,AAAA"
    );
    assert_eq!(m["content"][2]["text"], "missing");
}

#[test]
fn broken_arguments_do_not_become_empty_input() {
    for arg in [
        json!("[]"),
        json!("1"),
        json!(r#"{"a":"\q"}"#),
        json!("null"),
        json!("{"),
        Value::Null,
    ] {
        let v = json!({"choices":[{"finish_reason":"tool_calls","message":{"tool_calls":[{"id":"c","function":{"name":"f","arguments":arg}}]}}]});
        assert_eq!(from_chat(&v), Err(INVALID_TOOL));
    }
}

#[test]
fn invalid_fragment_ends_in_one_error() {
    let mut ev = Events::new(1);
    ev.feed(r#"{"id":"chatcmpl-a","choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"f","arguments":"["}}]}}]}"#);
    let mut out = ev.feed(r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#);
    out.extend(ev.feed("[DONE]"));
    assert_eq!(out.len(), 1, "{out:?}");
    assert_eq!(out[0]["type"], "error");
}

#[test]
fn corrupt_chunk_is_one_terminal_error() {
    for invalid in [r#"{"choices":"#, "[]", "false"] {
        let mut ev = Events::new(1);
        ev.feed(r#"{"id":"a","choices":[{"delta":{"content":"hi"}}]}"#);
        let rows = ev.feed(invalid);
        assert_eq!(rows.len(), 1, "{invalid}");
        assert_eq!(rows[0]["error"]["type"], "api_error");
        assert!(ev.feed("[DONE]").is_empty());
    }
}

#[tokio::test]
async fn incomplete_stream_ends_with_one_error() {
    use axum::body::Body;
    use futures_util::stream::iter;
    let first = Bytes::from_static(
        b"data: {\"id\":\"a\",\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\n",
    );
    for broken_body in [false, true] {
        let mut chunks = vec![Ok(first.clone())];
        if broken_body {
            chunks.push(Err(std::io::Error::other("private implementation detail")));
        }
        let r = stream::convert(Response::new(Body::from_stream(iter(chunks))));
        let bytes = axum::body::to_bytes(r.into_body(), 8192).await.unwrap();
        let data = std::str::from_utf8(&bytes).unwrap();
        assert_eq!(data.matches("event: error").count(), 1, "{data}");
        assert!(
            data.contains("api_error")
                && !data.contains("private")
                && !data.contains("message_stop")
        );
    }
}

#[tokio::test]
async fn split_crlf_and_multiline_data() {
    use axum::body::Body;
    use futures_util::stream::iter;
    let s = concat!(
        ": ping\r\n\r\n",
        "data: {\"id\":\"a\",\r\n",
        "data: \"choices\":[{\"delta\":{\"content\":\"ä🚀\"},\"finish_reason\":\"stop\"}]}\r\n\r\n",
        "data: [DONE]\r\n\r\n",
    );
    let chunks = s
        .as_bytes()
        .iter()
        .map(|b| Ok::<_, Infallible>(Bytes::from(vec![*b])))
        .collect::<Vec<_>>();
    let r = stream::convert(Response::new(Body::from_stream(iter(chunks))));
    let bytes = axum::body::to_bytes(r.into_body(), 8192).await.unwrap();
    let data = std::str::from_utf8(&bytes).unwrap();
    assert!(
        data.contains("ä🚀") && data.contains("event: ping") && !data.contains("event: error"),
        "{data}"
    );
    assert_eq!(data.matches("event: message_stop").count(), 1, "{data}");
}

#[test]
fn incomplete_tool_identity_is_never_an_executable_call() {
    for call in [
        json!({"id":"c","function":{"arguments":"{}"}}),
        json!({"function":{"name":"f","arguments":"{}"}}),
    ] {
        let request = json!({"id":"chatcmpl-a","choices":[{"message":{"tool_calls":[call]},"finish_reason":"tool_calls"}]});
        assert!(from_chat(&request).is_err());
        let mut ev = Events::new(3);
        let mut events=ev.feed(&json!({"id":"chatcmpl-a","choices":[{"delta":{"tool_calls":[call]},"finish_reason":"tool_calls"}]}).to_string());
        events.extend(ev.feed("[DONE]"));
        assert_eq!(events.last().unwrap()["type"], "error");
        assert!(
            events
                .iter()
                .all(|e| e["type"] != "content_block_start" && e["type"] != "message_stop")
        );
    }
}

#[test]
fn absent_chat_result_cannot_be_a_successful_message() {
    for bad in [
        Value::Null,
        json!({}),
        json!({"choices":[{"finish_reason":"tool_calls","message":{}}]}),
    ] {
        assert!(from_chat(&bad).is_err());
    }
}
