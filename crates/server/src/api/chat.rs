//! The chat completions endpoint.

use super::*;

mod sink;
use sink::{CancelOnDrop, ChatSink, Msg};

pub(super) async fn respond(
    app: Arc<App>,
    slot: Admission,
    body: Bytes,
    anthropic: bool,
) -> Response {
    match chat_inner(app, slot, body, anthropic).await {
        Ok(r) => r,
        Err(e) => e.into_response(),
    }
}

async fn chat_inner(
    app: Arc<App>,
    slot: Admission,
    body: Bytes,
    anthropic: bool,
) -> Result<Response, ApiError> {
    drop(app.awake()?);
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
    let scope = req["metadata"]["session_id"]
        .as_str()
        .zip(req["metadata"]["branch_id"].as_str())
        .filter(|(s, b)| !s.is_empty() && !b.is_empty() && s.len() <= 160 && b.len() <= 80)
        .filter(|_| app.config["h20_side"] == true)
        .map(|pair| json!(pair).to_string());
    let side = if let Some(value) = req.get("h20_side") {
        if scope.is_none()
            || !cache_prompt
            || !images.is_empty()
            || req["native_checkpoint"] == true
            || !matches!(value.as_u64(), Some(2048 | 4096))
            || swarm.is_some()
            || !req["swarm_pair"].is_null()
            || continues
            || call_seed.is_some()
            || (thinking && par.think_budget.is_some())
        {
            return Err(ApiError::bad(
                "unsupported side configuration or missing scope",
            ));
        }
        Some(value.as_u64().unwrap() as usize)
    } else {
        None
    };
    // Send admission headers after enqueue, before Main finishes prefill.
    let acknowledge = par.stream && scope.is_some() && req["h20_admit"] == true && side.is_none();
    if let Some(s) = spans.filter(|_| side.is_none()) {
        s.commit();
    }
    // a streaming answer shows a tool call while it is written (a long `write_file`)
    let tool_id = tools.as_ref().and_then(|_| app.tok.token_id("<tool_call>"));
    // Greedy tool calls must be independent of which conversation ran last.
    // Private text replies inherit tool definitions but must start at their leased fork.
    let match_prefill =
        side.is_none() && tools.is_some() && images.is_empty() && par.sampling.temp <= 0.0;
    let mut text = TextStream::new(thinking, par.stops, tools).incremental(par.stream);
    if continues {
        text = text.continued();
    }
    if let Some(seed) = &call_seed {
        text = text.in_call(seed);
    }

    let id = format!(
        "chatcmpl-{:x}{:04x}",
        now(),
        app.next_id.fetch_add(1, Ordering::Relaxed) & 0xffff
    );
    let (tx, mut rx) = unbounded_channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let guard = CancelOnDrop(cancel.clone());
    {
        let _admission = app.awake()?;
        let task = app.metrics.requests.fetch_add(1, Ordering::Relaxed) + 1;
        app.metrics.pending.fetch_add(1, Ordering::Relaxed);
        let job = Job {
            req: GenRequest {
                scope: scope.map(|owner| {
                    Box::new(crate::worker::Scope {
                        owner,
                        side,
                        tool_start: side.and(tool_id),
                    })
                }),
                checkpoint_read_only: req["checkpoint_read_only"] == true,
                checkpoint_interval: req["checkpoint_interval"]
                    .as_u64()
                    .unwrap_or_default()
                    .min(u32::MAX as u64) as u32,
                checkpoint: app.config.get("native_checkpoint").is_some()
                    && req["native_checkpoint"] == true,
                swarm_pair: swarm::pair(&req["swarm_pair"]).map(Box::new),
                swarm: swarm.map(Box::new),
                cache_prompt,
                match_prefill,
                prompt: ids,
                images,
                max_tokens: par.max_tokens,
                sampling: par.sampling,
                seed: par.seed,
                thinking,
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
                task,
                return_progress: par.stream && req["return_progress"] == true,
                text,
                tx,
                _slot: slot.clone(),
                finished: false,
                diagnostic: sink::diagnostic(
                    &app,
                    &id,
                    par.think_budget.filter(|_| thinking),
                    anthropic,
                ),
            }),
            cancel,
            queued: std::time::Instant::now(),
        };
        if app.jobs.send(Command::Gen(Box::new(job))).is_err() {
            return Err(Failure::Unavailable("the engine thread is gone".into()).into());
        }
    }
    let gone = || ApiError::from(Failure::Internal("the engine thread is gone".into()));
    let created = now();

    // Failures before the first token (load refused, GPU error) get a proper status code — for a
    // streaming request only if they come at once: a client must not wait for the headers while the
    // request sits in the queue or its prompt is decoded.
    let first = if acknowledge {
        None
    } else if par.stream {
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
                Msg::Progress(_) => unreachable!("progress is streaming only"),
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
        // Only the private Side protocol has a known incremental reader.
        // Ordinary clients still need the cumulative-delta workaround.
        head: [Some(String::new()), side.is_none().then(String::new)],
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
            Some(Msg::Progress(p)) => {
                let mut chunk = st.delta(json!({}));
                chunk["prompt_progress"] = prompt_progress(p);
                out.push(chunk.to_string());
            }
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
