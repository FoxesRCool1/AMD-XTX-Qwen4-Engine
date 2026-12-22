//! The streaming answer: chat completions chunks in, Messages events out.

use super::*;
use futures_util::{StreamExt, stream};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Block {
    Thinking,
    Text,
    Tool(u64),
}

/// The state of one answer's events.
pub(super) struct Events {
    prompt_tokens: u64,
    started: bool,
    terminal: bool,
    arguments: String,
    open: Option<Block>,
    index: usize,
    stop: &'static str,
    sequence: Value,
    diagnostic: Option<Value>,
    usage: Value,
}

impl Events {
    pub(super) fn new(prompt_tokens: u64) -> Events {
        Events {
            prompt_tokens,
            started: false,
            terminal: false,
            arguments: String::new(),
            open: None,
            index: 0,
            stop: "end_turn",
            sequence: Value::Null,
            diagnostic: None,
            usage: json!({"output_tokens": 0}),
        }
    }

    fn fail(&mut self, message: &str) -> Value {
        self.terminal = true;
        json!({"type":"error","error":{"type":"api_error","message":message}})
    }

    fn close(&mut self, out: &mut Vec<Value>) -> bool {
        if self.terminal {
            return false;
        }
        // A length cut can leave a partial object. Preserve the fragments
        // and max_tokens without manufacturing the missing JSON suffix.
        if matches!(self.open, Some(Block::Tool(_)))
            && self.stop != "max_tokens"
            && tool_input(&self.arguments).is_none()
        {
            out.push(self.fail(INVALID_TOOL));
            return false;
        }
        self.arguments.clear();
        if self.open.take().is_some() {
            out.push(json!({"type": "content_block_stop", "index": self.index}));
            self.index += 1;
        }
        true
    }

    fn start(&mut self, block: Block, content: Value, out: &mut Vec<Value>) {
        if !self.close(out) {
            return;
        }
        self.open = Some(block);
        out.push(
            json!({"type": "content_block_start", "index": self.index, "content_block": content}),
        );
    }

    fn delta(&self, delta: Value, out: &mut Vec<Value>) {
        if self.terminal {
            return;
        }
        out.push(json!({"type": "content_block_delta", "index": self.index, "delta": delta}));
    }

    /// The events of one `data:` payload.
    pub(super) fn feed(&mut self, data: &str) -> Vec<Value> {
        let mut out = Vec::new();
        if self.terminal {
            return out;
        }
        if data == "[DONE]" {
            if !self.close(&mut out) {
                return out;
            }
            self.terminal = true;
            let mut last = json!({
                "type": "message_delta",
                "delta": {"stop_reason": self.stop, "stop_sequence": self.sequence},
                "usage": self.usage,
            });
            if let Some(d) = self.diagnostic.take() {
                last["crimson"] = d;
            }
            out.push(last);
            out.push(json!({"type": "message_stop"}));
            return out;
        }
        if data.trim().is_empty() {
            return out;
        }
        let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(data) else {
            return vec![self.fail("invalid streaming response")];
        };
        if let Some(e) = v.get("error") {
            self.terminal = true;
            out.push(
                json!({"type": "error", "error": {"type": "api_error", "message": e["message"]}}),
            );
            return out;
        }
        if !self.started {
            self.started = true;
            out.push(json!({"type": "message_start", "message": {
                "id": message_id(str_of(&v, "id")),
                "type": "message",
                "role": "assistant",
                "model": v["model"],
                "content": [],
                "stop_reason": null,
                "stop_sequence": null,
                "usage": {
                    "input_tokens": self.prompt_tokens,
                    "cache_read_input_tokens": 0,
                    "cache_creation_input_tokens": 0,
                    "output_tokens": 0,
                },
            }}));
        }
        if let Some(p) = v.get("prompt_progress") {
            out.push(json!({"type":"ping","crimson":{"prompt_progress":p}}));
        }
        if let Some(d) = v.get("crimson") {
            self.diagnostic = Some(d.clone());
        }
        if let Some(t) = v.get("timings") {
            let n = |k: &str| t[k].as_u64().unwrap_or(0);
            self.usage = json!({
                "input_tokens": n("prompt_n"),
                "cache_read_input_tokens": n("cache_n"),
                "output_tokens": n("predicted_n"),
            });
        }
        let choice = &v["choices"][0];
        let d = &choice["delta"];
        let thought = str_of(d, "reasoning_content");
        if !thought.is_empty() {
            if self.open != Some(Block::Thinking) {
                let b = json!({"type": "thinking", "thinking": "", "signature": ""});
                self.start(Block::Thinking, b, &mut out);
            }
            self.delta(
                json!({"type": "thinking_delta", "thinking": thought}),
                &mut out,
            );
        }
        let text = str_of(d, "content");
        if !text.is_empty() {
            if self.open != Some(Block::Text) {
                self.start(Block::Text, json!({"type": "text", "text": ""}), &mut out);
            }
            self.delta(json!({"type": "text_delta", "text": text}), &mut out);
        }
        for c in blocks(&d["tool_calls"]) {
            let i = c["index"].as_u64().unwrap_or(0);
            let f = &c["function"];
            if self.open != Some(Block::Tool(i)) {
                if !identified(c) {
                    out.push(self.fail(INVALID_RESULT));
                    return out;
                }
                let b = json!({"type": "tool_use", "id": c["id"], "name": f["name"], "input": {}});
                self.start(Block::Tool(i), b, &mut out);
            }
            if self.terminal {
                return out;
            }
            let args = str_of(f, "arguments");
            self.arguments.push_str(args);
            if !args.is_empty() {
                self.delta(
                    json!({"type": "input_json_delta", "partial_json": args}),
                    &mut out,
                );
            }
        }
        if let Some(f) = choice["finish_reason"].as_str() {
            self.sequence = v["stop_sequence"].clone();
            self.stop = stop_reason(f, &self.sequence);
        }
        out
    }
}

fn event(v: Value) -> Event {
    Event::default()
        .event(str_of(&v, "type"))
        .data(v.to_string())
}

/// Retain a split UTF-8 line and dispatch joined data fields only at a blank line.
#[derive(Default)]
struct Frame {
    line: Vec<u8>,
    data: String,
}

impl Frame {
    fn push(&mut self, chunk: &[u8], ev: &mut Events, out: &mut Vec<Value>) {
        for part in chunk.split_inclusive(|&b| b == b'\n') {
            if ev.terminal {
                break;
            }
            self.line.extend_from_slice(part);
            if !part.ends_with(b"\n") {
                break;
            }
            let Ok(line) = std::str::from_utf8(&self.line) else {
                out.push(ev.fail(INVALID_RESULT));
                break;
            };
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                if !self.data.is_empty() {
                    out.extend(ev.feed(&self.data));
                    self.data.clear();
                }
            } else if let Some(data) = line.strip_prefix("data:") {
                if !self.data.is_empty() {
                    self.data.push('\n');
                }
                self.data.push_str(data.strip_prefix(' ').unwrap_or(data));
            } else if line.starts_with(':') {
                out.push(json!({"type":"ping"}));
            }
            self.line.clear();
        }
    }
}

/// A streaming chat completions response as a streaming Messages response.
pub(super) fn convert(r: Response) -> Response {
    let prompt_tokens = r
        .headers()
        .get(PROMPT_HEADER)
        .and_then(|h| h.to_str().ok()?.parse().ok())
        .unwrap_or(0);
    let body = r.into_body().into_data_stream();
    let state = (body, Frame::default(), Events::new(prompt_tokens));
    let events = stream::unfold(state, |(mut body, mut frame, mut ev)| async move {
        if ev.terminal {
            return None;
        }
        let mut out = Vec::new();
        match body.next().await {
            Some(Ok(chunk)) => frame.push(&chunk, &mut ev, &mut out),
            // The upstream Chat adapter always supplies [DONE] or an error.
            // Dropping the downstream body cancels the job without polling here.
            Some(Err(_)) | None => out.push(ev.fail(INVALID_RESULT)),
        }
        Some((out, (body, frame, ev)))
    })
    .flat_map(|v| stream::iter(v.into_iter().map(event).map(Ok::<_, Infallible>)));
    Sse::new(events).into_response()
}
