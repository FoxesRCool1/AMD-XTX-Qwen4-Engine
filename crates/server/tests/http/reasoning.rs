//! Exercise the real chat parser with the byte vocabulary, including on model-free CI.
use super::*;

async fn check(r: &Rig, mut body: Value, expected: usize) {
    if body.get("messages").is_none() {
        body["messages"] = user("hi");
    }
    let (status, reply) = chat(r, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    let usage = &reply["usage"];
    assert_eq!(
        usage["completion_tokens_details"]["reasoning_tokens"], expected,
        "{reply}"
    );
    assert_eq!(usage["completion_tokens"], reply["timings"]["predicted_n"]);
    assert_eq!(
        usage["total_tokens"],
        usage["prompt_tokens"].as_u64().unwrap() + usage["completion_tokens"].as_u64().unwrap()
    );

    body["stream"] = json!(true);
    body["stream_options"] = json!({"include_usage": true});
    let (status, stream) = call(r, "POST", "/v1/chat/completions", Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{stream}");
    let chunks = events(&stream);
    assert_eq!(chunks.last().unwrap(), "[DONE]");
    let last: Value = serde_json::from_str(&chunks[chunks.len() - 2]).unwrap();
    assert_eq!(last["choices"], json!([]));
    assert_eq!(&last["usage"], usage);
}

#[tokio::test]
async fn reasoning_boundaries() {
    let r = transport("aé \n</think>ok</think>");
    // Each UTF-8 byte is a token, including whitespace trimmed from reasoning_content.
    for round in [1, 4, 16] {
        r.script.lock().unwrap().round = round;
        check(&r, json!({}), 5).await;
    }
    check(&r, json!({"max_tokens":3}), 3).await;
    check(&r, json!({"reasoning_effort":"off"}), 0).await;
    check(&transport("</think>ok"), json!({}), 0).await;
    check(
        &transport("abc</think>ok"),
        json!({"thinking_budget_tokens":10}),
        3,
    )
    .await;
    // End-of-generation is a control token even when the block never closed.
    check(&transport("abc"), json!({}), 3).await;
}

#[tokio::test]
async fn reasoning_forced_close_excludes_inserted_newline() {
    // Replay the worker’s forced close after the last generated reasoning token.
    for prefix in ["", "ab"] {
        let r = transport(&format!("{prefix}\n</think>\n\nanswer"));
        check(
            &r,
            json!({"thinking_budget_tokens":prefix.len()}),
            prefix.len(),
        )
        .await;
    }
}

#[tokio::test]
async fn reasoning_ends_at_enabled_tool_call_only() {
    let r = transport("go<tool_call>args</think>after");
    let tools =
        json!([{"type":"function","function":{"name":"lookup","parameters":{"type":"object"}}}]);
    check(&r, json!({"tools":tools}), 2).await;
    check(&r, json!({"tools":tools,"tool_choice":"none"}), 7).await;
    // A literal marker composed of ordinary IDs cannot close the block.
    let mut ids = r.app.tok.encode("</think>", false);
    ids.extend(r.app.tok.encode("x</think>done", true));
    r.script.lock().unwrap().reply_ids = Some(ids);
    check(&r, json!({}), 9).await;
}

#[tokio::test]
async fn reasoning_continuation_counts_only_new_tokens() {
    let r = transport("new</think>answer");
    let messages = json!([{"role":"user","content":"hi"},
                          {"role":"assistant","reasoning_content":"previous","content":"prefix"}]);
    check(&r, json!({"messages":messages}), 0).await;
    check(
        &r,
        json!({"messages":messages, "continue_final_message":"reasoning_content",
                    "add_generation_prompt":false}),
        3,
    )
    .await;
}
