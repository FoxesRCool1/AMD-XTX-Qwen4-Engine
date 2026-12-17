//! Exercise admission through the real router and capture the IDs at dispatch.
//! The stand-in worker never loads weights onto a device or executes tools.
use super::*;
use server::{api, worker};
use std::sync::{Arc, mpsc};

#[tokio::test]
async fn counted_cached_and_dispatched_prompts_agree() -> Result<()> {
    let Some(path) = model::gguf::locate::model() else {
        return Ok(());
    };
    let model = model::gguf::Model::open(path)?;
    let (tx, rx) = mpsc::channel();
    let mut app = api::App::new(&model, 131072, tx, Arc::default()).map_err(anyhow::Error::msg)?;
    app.config = json!({
        "profile":"Qwen4-35B-A3B UD-IQ4_XS","seq_ctx":131072,"seqs":1,
        "ngram":{"primary_sha256":PRIMARY},
        "capabilities":{"schema":1,"native_qwen4":true,"internal_positions":0}
    });
    let answer = app.tok.encode("</think>ok", true);
    let (sent, prompts) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        while let Ok(worker::Command::Gen(mut job)) = rx.recv() {
            let prompt_n = job.req.prompt.len();
            sent.send(job.req.prompt).unwrap();
            job.sink.tokens(&answer);
            job.sink.finish(Ok(worker::GenStats {
                prompt_n,
                predicted_n: answer.len(),
                eog: true,
                ..Default::default()
            }));
        }
    });
    let mut b = Backend::native(api::router(Arc::new(app)));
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
