//! Chat completion events, including the final usage-only chunk on opt-in.

use super::*;

const MERGE: usize = 64;

impl ResponseStream {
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

    pub(super) fn response(self, prompt_len: usize) -> Response {
        let events = stream::unfold(self, |mut st| async move {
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
                    reasoning_tokens,
                    stop,
                    reason,
                }) => {
                    st.text(0, "", true, &mut out);
                    let tail = st.json.as_mut().map(|j| j.finish()).unwrap_or_default();
                    st.text(1, &tail, true, &mut out);
                    let mut last = st.chunk(json!([{
                        "index": 0, "delta": {}, "finish_reason": reason
                    }]));
                    if st.anthropic && reason == "stop" {
                        last["stop_sequence"] = json!(stop);
                    }
                    last["timings"] = timings(&stats);
                    st.diagnostic
                        .attach(&mut last, &stats, st.image_tokens, reasoning_tokens);
                    out.push(last.to_string());
                    if st.include_usage {
                        let mut u = st.chunk(json!([]));
                        u["usage"] = usage(&stats, st.image_tokens, reasoning_tokens);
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
        r
    }
}
