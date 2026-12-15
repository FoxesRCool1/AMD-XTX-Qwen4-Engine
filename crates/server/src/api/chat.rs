//! The chat completions endpoint.

use super::*;

enum Msg {
    Delta(Delta),
    Done {
        stats: Box<GenStats>,
        stopped: bool,
        /// The answer has tool calls.
        calls: bool,
    },
    Failed(Failure),
}

/// The worker-side end of one chat request.
struct ChatSink {
    app: Arc<App>,
    text: TextStream,
    tx: UnboundedSender<Msg>,
    _slot: Admission,
    finished: bool,
}

impl Drop for ChatSink {
    fn drop(&mut self) {
        // A dead worker drops its receiver (including queued jobs), and a
        // failed send returns the job. Neither path calls Sink::finish.
        if !self.finished {
            self.app.stopped.store(true, Ordering::Release);
            self.app.metrics.complete(None, false);
        }
    }
}

impl Sink for ChatSink {
    fn tokens(&mut self, toks: &[u32]) -> bool {
        let live = &self.app.metrics.live_tokens;
        live.fetch_add(toks.len() as u64, Ordering::Relaxed);
        let d = self.text.push_tokens(&self.app.tok, self.app.visible(toks));
        if !d.is_empty() && self.tx.send(Msg::Delta(d)).is_err() {
            return false;
        }
        !self.text.stopped() && !self.tx.is_closed()
    }

    fn finish(mut self: Box<Self>, result: Result<GenStats, Failure>) {
        self.finished = true;
        self.app
            .metrics
            .complete(result.as_ref().ok(), self.tx.is_closed());
        match result {
            Ok(stats) => {
                let d = self.text.finish();
                if !d.is_empty() {
                    let _ = self.tx.send(Msg::Delta(d));
                }
                let _ = self.tx.send(Msg::Done {
                    stats: Box::new(stats),
                    stopped: self.text.stopped(),
                    calls: self.text.tool_calls() > 0,
                });
            }
            Err(f) => {
                let _ = self.tx.send(Msg::Failed(f));
            }
        }
    }
}

/// Tells the worker that nobody reads the answer any more (the connection is gone).
struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub(super) async fn chat(
    State(app): State<Arc<App>>,
    Extension(slot): Extension<Admission>,
    body: Bytes,
) -> Response {
    match chat_inner(app, slot, body).await {
        Ok(r) => r,
        Err(e) => e.into_response(),
    }
}

async fn chat_inner(app: Arc<App>, slot: Admission, body: Bytes) -> Result<Response, ApiError> {
    let req = parse(&body)?;
    // rendering and tokenizing a long conversation takes tens of milliseconds
    let (req, prep, slot) = {
        let app = app.clone();
        tokio::task::spawn_blocking(move || {
            let p = prepare(&app, &req);
            (req, p, slot)
        })
        .await
        .map_err(|e| ApiError::from(Failure::Internal(e.to_string())))?
    };
    let cache_prompt = match req.get("cache_prompt") {
        Some(Value::Bool(v)) => *v,
        None | Some(Value::Null) => true,
        _ => return Err(ApiError::bad("\"cache_prompt\" must be a boolean")),
    };
    let prep = prep?;
    let par = chat_params(&app, &req, &prep)?;
    let Prepared {
        ids,
        images,
        image_tokens,
        thinking,
        continues,
        tools,
        call_seed,
        spans,
        ..
    } = prep;
    let prompt_len = ids.len();
    let swarm = swarm::advice(&app, &req, prompt_len, cache_prompt && images.is_empty())?;
    // the request is accepted: its spans are the tokenizer cache of the next one
    if let Some(s) = spans {
        s.commit();
    }
    // a streaming answer shows a tool call while it is written (a long `write_file`)
    let tool_id = tools.as_ref().and_then(|_| app.tok.token_id("<tool_call>"));
    let mut text = TextStream::new(thinking, par.stops, tools).incremental(par.stream);
    if continues {
        text = text.continued();
    }
    if let Some(seed) = &call_seed {
        text = text.in_call(seed);
    }

    let (tx, mut rx) = unbounded_channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let guard = CancelOnDrop(cancel.clone());
    app.metrics.requests.fetch_add(1, Ordering::Relaxed);
    app.metrics.pending.fetch_add(1, Ordering::Relaxed);
    let job = Job {
        req: GenRequest {
            checkpoint: app.config.get("native_checkpoint").is_some()
                && req["native_checkpoint"] == true,
            swarm_pair: swarm::pair(&req["swarm_pair"]).map(Box::new),
            swarm: swarm.map(Box::new),
            cache_prompt,
            prompt: ids,
            images,
            max_tokens: par.max_tokens,
            sampling: par.sampling,
            seed: par.seed,
            think_budget: par.think_budget.filter(|_| thinking).map(|n| {
                let end = "</think>";
                // a model without the token cannot close the block: no budget
                let end_id = app.tok.token_id(end).unwrap_or(u32::MAX);
                crate::budget::Budget {
                    n,
                    end_id,
                    tool_id,
                    forced: app.tok.encode(&format!("\n{end}\n\n"), true),
                }
            }),
        },
        sink: Box::new(ChatSink {
            app: app.clone(),
            text,
            tx,
            _slot: slot.clone(),
            finished: false,
        }),
        cancel,
        queued: std::time::Instant::now(),
    };
    if app.jobs.send(Command::Gen(job)).is_err() {
        return Err(Failure::Unavailable("the engine thread is gone".into()).into());
    }
    let gone = || ApiError::from(Failure::Internal("the engine thread is gone".into()));
    let id = format!(
        "chatcmpl-{:x}{:04x}",
        now(),
        app.next_id.fetch_add(1, Ordering::Relaxed) & 0xffff
    );
    let created = now();

    // Failures before the first token (load refused, GPU error) get a proper status code — for a
    // streaming request only if they come at once: a client must not wait for the headers while the
    // request sits in the queue or its prompt is decoded.
    let first = if par.stream {
        match tokio::time::timeout(app.stream_wait, rx.recv()).await {
            Ok(m) => Some(m.ok_or_else(gone)?),
            Err(_) => None,
        }
    } else {
        Some(rx.recv().await.ok_or_else(gone)?)
    };
    let first = match first {
        Some(Msg::Failed(f)) => return Err(f.into()),
        m => m,
    };

    if !par.stream {
        let first = first.unwrap();
        let (mut reasoning, mut content) = (String::new(), String::new());
        let mut calls_out = Vec::new();
        let mut msg = first;
        let (stats, stopped, calls) = loop {
            match msg {
                Msg::Delta(d) => {
                    reasoning += &d.reasoning;
                    content += &d.content;
                    calls_out.extend(d.tool_calls);
                }
                Msg::Done {
                    stats,
                    stopped,
                    calls,
                } => break (stats, stopped, calls),
                Msg::Failed(f) => return Err(f.into()),
            }
            msg = rx.recv().await.ok_or_else(gone)?;
        };
        drop(guard);
        if par.json {
            content = json_mode::json_only(&content).to_string();
        }
        let mut message = json!({"role": "assistant", "content": content});
        if !reasoning.is_empty() {
            message["reasoning_content"] = Value::String(reasoning);
        }
        if !calls_out.is_empty() {
            if message["content"] == "" {
                message["content"] = Value::Null;
            }
            message["tool_calls"] = tool_calls_json(&id, &calls_out);
        }
        return Ok(Json(json!({
            "id": id,
            "object": "chat.completion",
            "created": created,
            "model": app.model_id,
            "choices": [{"index": 0, "message": message, "finish_reason": finish_reason(&stats, stopped, calls)}],
            "usage": usage(&stats, image_tokens),
            "timings": timings(&stats),
        }))
        .into_response());
    }

    struct St {
        rx: UnboundedReceiver<Msg>,
        first: Option<Msg>,
        started: bool,
        done: bool,
        include_usage: bool,
        image_tokens: usize,
        n_calls: usize,
        /// JSON mode: the content passes through this ([`json_mode::JsonStream`]).
        json: Option<json_mode::JsonStream>,
        /// The starts of reasoning and content, merged up to [`MERGE`] characters (see the module
        /// docs); `None` once the part is flowing.
        head: [Option<String>; 2],
        id: String,
        created: u64,
        model: String,
        _guard: CancelOnDrop,
        _slot: Admission,
    }
    impl St {
        fn chunk(&self, choices: Value) -> Value {
            json!({
                "id": self.id,
                "object": "chat.completion.chunk",
                "created": self.created,
                "model": self.model,
                "choices": choices,
            })
        }
        fn delta(&self, delta: Value) -> Value {
            self.chunk(json!([{"index": 0, "delta": delta, "finish_reason": null}]))
        }
        /// Text of part `i` (0 reasoning, 1 content); `flush`: give out a merged start now.
        fn text(&mut self, i: usize, s: &str, flush: bool, out: &mut Vec<String>) {
            let key = ["reasoning_content", "content"][i];
            let s = match self.head[i].take() {
                Some(mut h) => {
                    h.push_str(s);
                    if !flush && h.len() < MERGE {
                        self.head[i] = Some(h);
                        return;
                    }
                    h
                }
                None => s.to_string(),
            };
            if !s.is_empty() {
                out.push(self.delta(json!({key: s})).to_string());
            }
        }
    }
    const MERGE: usize = 64;
    let st = St {
        rx,
        first,
        started: false,
        done: false,
        include_usage: par.include_usage,
        image_tokens,
        n_calls: 0,
        json: par.json.then(json_mode::JsonStream::new),
        head: [Some(String::new()), Some(String::new())],
        id,
        created,
        model: app.model_id.clone(),
        _guard: guard,
        _slot: slot,
    };
    let events = stream::unfold(st, |mut st| async move {
        if st.done {
            return None;
        }
        let msg = match st.first.take() {
            Some(m) => Some(m),
            None => st.rx.recv().await,
        };
        let mut out: Vec<String> = Vec::new();
        if !st.started {
            st.started = true;
            out.push(
                st.delta(json!({"role": "assistant", "content": null}))
                    .to_string(),
            );
        }
        match msg {
            Some(Msg::Delta(d)) => {
                // a later part ends the ones before it
                let content = !d.content.is_empty();
                let calls = !d.call_parts.is_empty();
                st.text(0, &d.reasoning, content || calls, &mut out);
                let text = match st.json.as_mut() {
                    Some(j) => j.push(&d.content),
                    None => d.content,
                };
                st.text(1, &text, calls, &mut out);
                if calls {
                    let calls = call_parts_json(&st.id, &mut st.n_calls, d.call_parts);
                    out.push(st.delta(json!({"tool_calls": calls})).to_string());
                }
            }
            Some(Msg::Done {
                stats,
                stopped,
                calls,
            }) => {
                st.text(0, "", true, &mut out);
                let tail = st.json.as_mut().map(|j| j.finish()).unwrap_or_default();
                st.text(1, &tail, true, &mut out);
                let mut last = st.chunk(json!([{
                    "index": 0, "delta": {}, "finish_reason": finish_reason(&stats, stopped, calls)
                }]));
                last["timings"] = timings(&stats);
                out.push(last.to_string());
                if st.include_usage {
                    let mut u = st.chunk(json!([]));
                    u["usage"] = usage(&stats, st.image_tokens);
                    out.push(u.to_string());
                }
                out.push("[DONE]".into());
                st.done = true;
            }
            Some(Msg::Failed(f)) => {
                out.push(ApiError::from(f).body().to_string());
                st.done = true;
            }
            None => {
                out.push(
                    ApiError::from(Failure::Internal("the engine thread is gone".into()))
                        .body()
                        .to_string(),
                );
                st.done = true;
            }
        }
        Some((out, st))
    })
    .flat_map(|v| {
        stream::iter(
            v.into_iter()
                .map(|s| Ok::<_, Infallible>(Event::default().data(s))),
        )
    });
    let alive = KeepAlive::new().interval(Duration::from_secs(10));
    let mut r = Sse::new(events).keep_alive(alive).into_response();
    r.headers_mut()
        .insert(anthropic::PROMPT_HEADER, prompt_len.into());
    Ok(r)
}
