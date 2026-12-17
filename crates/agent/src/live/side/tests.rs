use super::*;

// Render through the real adapter, Qwen template and tokenizer. The worker
// only records the admitted token IDs, without allocating a GPU session.
#[cfg(feature = "native")]
#[tokio::test]
async fn side_shares_main_tokens_up_to_the_generation_header() -> Result<()> {
    use server::{api, worker};
    use std::sync::{Arc, mpsc};
    let Some(path) = model::gguf::locate::model() else {
        return Ok(());
    };
    let model = model::gguf::Model::open(path)?;
    let (tx, rx) = mpsc::channel();
    let mut app = api::App::new(&model, 131072, tx, Arc::default()).map_err(anyhow::Error::msg)?;
    app.config = json!({"profile":"Qwen4-35B-A3B UD-IQ4_XS","seq_ctx":131072,"seqs":1,"h20_side":true,
        "capabilities":{"schema":1,"native_qwen4":true,"internal_positions":0}});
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
    let mut backend = Backend::native(api::router(Arc::new(app)));
    let config = backend.config().await?;
    for mode in [backend::Render::Adapter, backend::Render::Legacy] {
        backend.set_rendering(mode);
        for (n, level) in [None, Some("low"), Some("high"), Some("xhigh"), Some("off")]
            .into_iter()
            .enumerate()
        {
            let mut req = json!({"model": backend::chat_model(&config),
            "metadata":{"session_id":"one","branch_id":"main"},
            "messages":[{"role":"system","content":"Use the current tools."},
                {"role":"user","content":"example ".repeat(4500)}],
            "tools":[{"type":"function","function":{"name":format!("round_{n}"),"parameters":{"type":"object"}}}],
            "tool_choice":"auto","max_tokens":512,"stream":true,"stream_options":{"include_usage":true}});
            experiments::effort(&mut req, level);
            backend.complete(&req).await?;
            let (_, ready) = tokio::sync::watch::channel(true);
            Snapshot::current(1, &req, &config, ready)
                .answer(&mut backend, "why?", &mut Thread::default(), 1, None)
                .await?;
            let (main, side) = (prompts.try_recv()?, prompts.try_recv()?);
            let shared = main.iter().zip(&side).take_while(|(a, b)| a == b).count();
            eprintln!("{level:?}: shared {shared}/{}", main.len());
            assert!(
                shared + 8 >= main.len(),
                "{level:?}: shared {shared}/{}",
                main.len()
            );
        }
    }
    drop(backend);
    worker.join().unwrap();
    Ok(())
}

#[test]
fn streamed_checkpoint_miss_is_retryable_only_before_side_output() {
    use inference::Failure;
    let miss = b"data: {\"error\":{\"type\":\"side_checkpoint_unavailable\",\"code\":503}}\n\n";
    for (side, delta, retry) in [
        (true, json!({"role":"assistant","content":null}), true),
        (true, json!({"content":"partial"}), false),
        (true, json!({"reasoning_content":"partial"}), false),
        (false, json!({"role":"assistant"}), false),
    ] {
        let mut decoder = wire::Decoder::default();
        if side {
            decoder.side_channel();
        }
        let event = json!({"choices":[{"delta":delta}]});
        decoder
            .push(format!("data: {event}\n\n").as_bytes(), true, 0)
            .unwrap();
        let err = decoder.push(miss, true, 1).unwrap_err();
        assert_eq!(
            Failure::classify(&err) == Some(Failure::SideCheckpoint),
            retry
        );
    }
}
