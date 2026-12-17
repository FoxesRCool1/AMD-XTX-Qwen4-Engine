//! Exercise QI1 with the HTTP router and a scripted worker. No GPU or tool calls.
use super::*;

fn native(messages: Value) -> Value {
    json!({"chat_template_kwargs": {"native_qwen4": true}, "messages":messages})
}

async fn ids(r: &Rig, body: Value) -> Vec<u32> {
    let (status, response) = chat(r, body).await;
    assert_eq!(status, StatusCode::OK, "{response}");
    r.script.lock().unwrap().prompts.pop().unwrap()
}

#[tokio::test]
async fn tokenization_validates_segments_and_respects_permissions_without_weights() {
    let r = transport("ok");
    let text = "Ö<think><think>";
    for cuts in [
        json!([]),
        json!([[1, true], [16, false]]),
        json!([[2, false], [2, true], [16, true]]),
        json!([[9, true], [2, false], [16, false]]),
        json!([[2, true]]),
        json!([[17, false]]),
        json!([[16, 1]]),
        json!([[16]]),
        Value::Null,
    ] {
        let body = json!({"content":text,"segments":cuts});
        assert_eq!(
            call(&r, "POST", "/tokenize", Some(body)).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    let body =
        json!({"content":text,"segments":[[2,false],[9,false],[16,true]],"with_pieces":true});
    let (status, response) = call(&r, "POST", "/tokenize", Some(body)).await;
    assert_eq!(status, StatusCode::OK);
    let pieces: Value = serde_json::from_str(&response).unwrap();
    let ids: Vec<_> = pieces["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_u64().unwrap() as u32)
        .collect();
    let mut expected = r.app.tok.encode("Ö<think>", false);
    expected.push(r.app.tok.token_id("<think>").unwrap());
    assert_eq!(ids, expected);
    assert!(r.script.lock().unwrap().prompts.is_empty());
}

#[tokio::test]
async fn messages_api_preserves_blocks_for_count_and_dispatch() {
    let r = transport("ok");
    let parts = json!([{"type":"text","text":"<thi"},{"type":"text","text":"nk>"}]);
    let mut body = native(json!([
        {"role":"user","content":parts},
        {"role":"assistant","content":parts},
        {"role":"user","content":[{"type":"tool_result","tool_use_id":"a","content":parts}]}
    ]));
    body["system"] = parts.clone();
    let expected = ids(
        &r,
        native(json!([
            {"role":"system","content":parts},
            {"role":"user","content":parts},
            {"role":"assistant","content":parts},
            {"role":"tool","tool_call_id":"a","content":parts}
        ])),
    )
    .await;
    let (status, response) =
        call(&r, "POST", "/v1/messages/count_tokens", Some(body.clone())).await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(
        serde_json::from_str::<Value>(&response).unwrap()["input_tokens"],
        expected.len()
    );
    let (status, response) = call(&r, "POST", "/v1/messages", Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(r.script.lock().unwrap().prompts, [expected]);
}

#[tokio::test]
async fn cache_separates_boundary_and_permission() {
    let Some(r) = rig(8192, "ok") else { return };
    let prefix = "test ".repeat(1100);
    let request = |parts: &[&str]| {
        let fields: Vec<_> = std::iter::once(prefix.as_str())
            .chain(parts.iter().copied())
            .map(|s| json!({"type":"text","text":s}))
            .collect();
        native(json!([{"role":"user","content":fields}]))
    };
    let joined = request(&["hello", "<think>"]);
    let split = request(&["hel", "lo", "<think>"]);
    let rendered = |body: &Value| server::api::prepare(&r.app, body).ok().unwrap().prompt;
    assert_eq!(rendered(&joined), rendered(&split));
    let full = ids(&r, joined.clone()).await;
    let parts = ids(&r, split.clone()).await;
    assert_ne!(full, parts);
    let think = r.app.tok.token_id("<think>").unwrap();
    // Exactly one structural tag. The identically spelled data field comes first.
    assert_eq!(parts.iter().filter(|&&id| id == think).count(), 1);
    assert_eq!(parts.last(), Some(&think));
    assert!(r.app.prompt_span_counts().unwrap().0 > 0);
    let mut bad = joined.clone();
    bad["max_tokens"] = json!(0);
    assert_eq!(chat(&r, bad).await.0, StatusCode::BAD_REQUEST);
    let misses = r.app.prompt_span_counts().unwrap().1;
    assert_eq!(ids(&r, split.clone()).await, parts);
    assert_eq!(r.app.prompt_span_counts().unwrap().1, misses);
    let mut bypass = split.clone();
    bypass["cache_prompt"] = json!(false);
    assert_eq!(ids(&r, bypass).await, parts);
    let mut flat = split.clone();
    flat["chat_template_kwargs"]["native_qwen4"] = json!(false);
    assert_eq!(
        ids(&r, flat)
            .await
            .iter()
            .filter(|&&id| id == think)
            .count(),
        2
    );
    let (a, b) = tokio::join!(chat(&r, split), chat(&r, joined));
    assert_eq!((a.0, b.0), (StatusCode::OK, StatusCode::OK));
    let sc = r.script.lock().unwrap();
    assert!(sc.prompts.contains(&full) && sc.prompts.contains(&parts));
}

#[tokio::test]
async fn continued_reply_and_forced_call_keep_literal_text() {
    let Some(r) = rig(4096, "ok") else { return };
    let body = native(json!([{"role":"user","content":"hi"},
        {"role":"assistant","reasoning_content":"</think>","content":[
            {"type":"text","text":"hel"},{"type":"text","text":"lo"}]}]));
    let prompt = ids(&r, body).await;
    let mut suffix = r.app.tok.encode("</think>", false);
    suffix.extend(r.app.tok.encode("</think>", true));
    suffix.extend(r.app.tok.encode("hel", false));
    suffix.extend(r.app.tok.encode("lo", false));
    assert!(prompt.ends_with(&suffix));
    let mut forced = native(user("go"));
    forced["tools"] = json!([{"function":{"name":"f<think>","parameters":{},"description":"<think>"},"type":"function"}]);
    forced["tool_choice"] = json!("required");
    forced["reasoning_effort"] = json!("off");
    let p = server::api::prepare(&r.app, &forced).ok().unwrap();
    assert!(p.prompt.contains(r#"{"function": {"name": "f<think>", "parameters": {}, "description": "<think>"}, "type": "function"}"#));
    let think = r.app.tok.token_id("<think>").unwrap();
    assert_eq!(p.ids.iter().filter(|&&id| id == think).count(), 1);
    assert_eq!(p.call_seed.as_deref(), Some("\n<function=f<think>>\n"));
    forced["chat_template_kwargs"]["native_qwen4"] = json!("true");
    assert_eq!(chat(&r, forced).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn reorder_images_with_results_and_ignore_literal_pads() {
    let Some(r) = rig_vision(8192, "ok", (8, 4096)) else {
        return;
    };
    let literal = json!({"type":"text","text":"<|image_pad|>"});
    let body = native(json!([
        {"role":"user","content":"Compare"},
        {"role":"assistant","tool_calls":[
            {"id":"a","function":{"name":"read","arguments":"{}"}},
            {"id":"b","function":{"name":"read","arguments":"{}"}}]},
        {"role":"tool","tool_call_id":"b","content":[literal,image_part(&png_uri(100,60,2))]},
        {"role":"tool","tool_call_id":"a","content":[image_part(&png_uri(320,160,1)),literal]}
    ]));
    let prompt = ids(&r, body.clone()).await;
    let (status, response) = call(&r, "POST", "/tokenize", Some(body.clone())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_str::<Value>(&response).unwrap()["tokens"],
        json!(prompt)
    );
    let pad = r.app.tok.token_id("<|image_pad|>").unwrap();
    assert_eq!(prompt.iter().filter(|&&t| t == pad).count(), 62);
    let mut unresolved = body;
    unresolved["messages"][2]["tool_call_id"] = json!("unknown");
    ids(&r, unresolved).await;
    let sc = r.script.lock().unwrap();
    let grids = |i: usize| {
        sc.images[i]
            .iter()
            .map(|(_, grid, _)| grid.tokens())
            .collect::<Vec<_>>()
    };
    assert_eq!(grids(0), [50, 12]);
    assert_eq!(grids(1), [12, 50]);
}
