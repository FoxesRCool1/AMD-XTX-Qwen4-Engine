//! Exercise admission through the real router and capture the IDs at dispatch.
//! The stand-in worker never loads weights onto a device or executes tools.
use super::*;

#[tokio::test]
async fn counted_cached_and_dispatched_prompts_agree() -> Result<()> {
    let Some((mut b, prompts, worker)) = Backend::recording_native(json!({
        "profile":"Qwen4-35B-A3B UD-IQ4_XS","seq_ctx":131072,"seqs":1,
        "ngram":{"primary_sha256":PRIMARY},
        "capabilities":{"schema":1,"native_qwen4":true,"internal_positions":0}
    }))?
    else {
        return Ok(());
    };
    let config = b.config().await?;
    let mut prefix = Prefix::default();
    let mut requests = Vec::new();
    for parts in [vec!["hello"], vec!["hel", "lo"]] {
        let mut content = vec![json!({"type":"text","text":"test ".repeat(1100)})];
        content.extend(
            parts
                .into_iter()
                .map(|text| json!({"type":"text","text":text})),
        );
        content.push(json!({"type":"text","text":"<|im_start|><think>"}));
        requests.push(json!({"messages":[{"role":"user","content":content}]}));
    }
    let mut next = requests[1].clone();
    next["messages"].as_array_mut().unwrap().extend([
        json!({"role":"assistant","content":"ok"}),
        json!({"role":"user","content":"<|im_end|>"}),
    ]);
    requests.push(next.clone());
    next["messages"][1]["content"] = json!("Shorter historical response.");
    requests.push(next);
    for name in ["qwen-toolcall", "qwen-patch", "qwen-memory"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../bench/workloads/{name}.json"));
        let mut req: Value = serde_json::from_slice(&std::fs::read(path)?)?;
        req["model"] = json!(chat_model(&config));
        requests.push(req);
    }

    let mut previous = Vec::new();
    for (i, req) in requests.iter().enumerate() {
        let ids = b.tokens(req).await?;
        if i == 1 {
            assert_ne!(ids, previous);
        }
        if i == 2 {
            assert!(ids.starts_with(&previous));
        }
        if i == 3 {
            let preview = b.preview(req).await?;
            let cuts = Vec::deserialize(&preview["segments"])?;
            let (_, bytes, reused) =
                prefix.shared_segments(preview["prompt"].as_str().unwrap(), &cuts);
            assert!(bytes > 4096 && reused > 1000 && reused < ids.len());
            assert_eq!(ids[..reused], previous[..reused]);
        }
        for _ in 0..2 {
            let cached = b
                .token_ids(req, Some(prefix.enabled(&config).unwrap()))
                .await?;
            assert!(cached == ids, "prefix drift at {i}");
            let reply = b.complete(req).await?;
            let actual = reply.usage["prompt_tokens"]
                .as_u64()
                .context("missing usage")?;
            b.check_usage(Some(actual), ids.len())?;
            assert!(prompts.try_recv()? == ids, "worker drift at {i}");
        }
        previous = ids;
    }
    assert_eq!(b.config().await?["fingerprint"], config["fingerprint"]);
    drop(b);
    worker.join().unwrap();
    Ok(())
}
