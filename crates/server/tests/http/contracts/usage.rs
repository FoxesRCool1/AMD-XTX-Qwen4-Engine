//! Same actual parser, independently calculated token and cache expectations.
use super::*;

#[tokio::test]
async fn prompt_cache_and_thinking_are_counted_once() {
    let reply = format!("{}</think>{}", "r".repeat(40), "a".repeat(78));
    let r = scripted(
        fixture::model(),
        131072,
        &reply,
        Duration::from_secs(2),
        None,
        false,
    );
    for (enabled, cache) in [(true, 0), (true, 8000), (false, 0), (true, 10000)] {
        r.script.lock().unwrap().cache_n = cache;
        for path in [CHAT, MESSAGES] {
            let mut req = json!({"messages":user(&"p".repeat(9999)),"cache_prompt":enabled});
            for stream in [false, true] {
                if stream && path == CHAT {
                    let bare = answer(&r, path, req.clone(), true).await;
                    assert!(bare.iter().all(|v| v.get("usage").is_none()));
                    req["stream_options"] = json!({"include_usage":true});
                }
                let rows = answer(&r, path, req.clone(), stream).await;
                assert_eq!(
                    r.script.lock().unwrap().prompts.last().unwrap().len(),
                    10000
                );
                assert_eq!(r.script.lock().unwrap().cache_prompt.last(), Some(&enabled));
                if path == CHAT {
                    let last = rows.last().unwrap();
                    if stream {
                        assert_eq!(last["choices"], json!([]));
                    }
                    assert_eq!(
                        last["usage"],
                        json!({
                            "prompt_tokens":10000,"completion_tokens":120,"total_tokens":10120,
                            "prompt_tokens_details":{"cached_tokens":cache},
                            "completion_tokens_details":{"reasoning_tokens":40}
                        })
                    );
                    let t = &rows[rows.len() - 1 - usize::from(stream)]["timings"];
                    assert_eq!(t["prompt_n"], 10000 - cache);
                    assert_eq!(t["cache_n"], cache);
                    if cache == 10000 {
                        assert_eq!(t["prompt_per_token_ms"], 0.0);
                        assert_eq!(t["prompt_per_second"], 0.0);
                    }
                } else {
                    let last = if stream {
                        &rows[rows.len() - 2]
                    } else {
                        &rows[0]
                    };
                    assert_eq!(last["usage"]["input_tokens"], 10000 - cache);
                    assert_eq!(last["usage"]["cache_read_input_tokens"], cache);
                    assert_eq!(last["usage"]["output_tokens"], 120);
                    let initial = if stream {
                        &rows[0]["message"]
                    } else {
                        &rows[0]
                    };
                    assert_eq!(initial["usage"]["cache_creation_input_tokens"], 0);
                    if stream {
                        assert_eq!(initial["usage"]["input_tokens"], 10000);
                        assert_eq!(rows[1]["content_block"]["type"], "thinking");
                        assert_eq!(rows[2]["delta"]["thinking"], "r".repeat(40));
                        assert_eq!(rows[3]["type"], "content_block_stop");
                        assert_eq!(rows[4]["content_block"]["type"], "text");
                    }
                }
            }
        }
    }
}
