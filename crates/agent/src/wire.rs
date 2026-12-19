//! Crimson emits one JSON data line per SSE event. Keep bytes until LF.
use super::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
mod output;
mod strict;
use output::{Event, Output};
pub(crate) use strict::parse;

#[derive(Default, Serialize, Deserialize, Clone, Debug)]
pub struct Call {
    pub id: String,
    pub name: String,
    pub arguments: String,
}
impl Call {
    pub fn message(&self) -> Value {
        json!({"type":"function","id":self.id,"function":{"name":self.name,"arguments":self.arguments}})
    }
}
#[derive(Default)]
pub struct Reply {
    pub generation: String,
    pub serial_only: bool,
    pub text: String,
    pub reasoning_bytes: usize,
    pub calls: BTreeMap<usize, Call>,
    pub usage: Value,
    pub timings: Value,
    pub finish: String,
    pub visible_ms: Option<u64>,
    pub tool_ms: Option<u64>,
}
#[derive(Default)]
pub struct Decoder {
    text_only: bool,
    side: bool,
    buf: Vec<u8>,
    output: Output,
    done: bool,
    id: Option<String>,
    total: usize,
}
pub(super) fn error_detail(value: &Value, fallback: &str) -> String {
    let error = value.get("error").unwrap_or(value);
    let text = error["message"]
        .as_str()
        .or_else(|| error.as_str())
        .unwrap_or(fallback);
    ui::clean(&text[..text.floor_char_boundary(1024)])
}

impl Decoder {
    pub(crate) fn new(text_only: bool, request: Option<&str>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut decoder = Self {
            text_only,
            ..Default::default()
        };
        decoder.output.reply.generation = request
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("local-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
        decoder
    }
    pub(crate) fn side_channel(&mut self) {
        self.side = true;
        self.text_only = true;
    }
    pub fn fail(&mut self) {
        let _ = self.output.apply(Event::Error);
    }
    pub fn text(&self) -> &str {
        &self.output.reply.text
    }
    fn event(&mut self, v: Value, stream: bool) -> Result<()> {
        ensure!(!self.done, "failed stream");
        if v.get("error").is_some() {
            let kind = inference::Failure::response(
                v["error"]["code"]
                    .as_u64()
                    .and_then(|code| code.try_into().ok())
                    .unwrap_or_default(),
                "/v1/chat/completions",
                &v,
            );
            // A lease refusal can follow the SSE role header, but never
            // retry a stream that has already generated anything.
            if kind == inference::Failure::SideCheckpoint {
                let r = &self.output.reply;
                ensure!(
                    self.side
                        && r.text.is_empty()
                        && r.reasoning_bytes == 0
                        && r.calls.is_empty()
                        && r.finish.is_empty()
                        && r.usage.is_null(),
                    "unexpected checkpoint error after admission"
                );
            }
            return Err(kind.diagnostic(format!(
                "failed stream · {}",
                error_detail(&v, "server error")
            )));
        }

        if !v["id"].is_null() {
            let id = v["id"].as_str().context("invalid stream id")?;
            ensure!(self.id.get_or_insert(id.into()) == id, "mixed streams");
        }
        let out = &mut self.output;
        if !v["usage"].is_null() {
            out.apply(Event::Usage(&v["usage"]))?;
        }
        if !v["timings"].is_null() {
            out.reply.timings = v["timings"].clone();
        }
        let choices = v["choices"].as_array().context("missing choices")?;
        if choices.is_empty() {
            return Ok(());
        }
        let c = &choices[0];
        ensure!(
            choices.len() == 1
                && out.reply.finish.is_empty()
                && c.get("index").is_none_or(|i| i == 0),
            "unexpected choice"
        );
        let (key, other) = if stream {
            ("delta", "message")
        } else {
            ("message", "delta")
        };
        let d = &c[key];
        ensure!(
            d.is_object()
                && c.get(other).is_none()
                && d.get("role").is_none_or(|r| r == "assistant")
                && d["function_call"].is_null(),
            "invalid assistant channel"
        );
        fn optional(v: &Value) -> Result<&str> {
            if v.is_null() {
                Ok("")
            } else {
                v.as_str().context("expected string delta")
            }
        }
        out.apply(Event::Text(optional(&d["content"])?))?;
        out.apply(Event::ReasoningBytes(
            optional(&d["reasoning_content"])?.len(),
        ))?;
        if !d["tool_calls"].is_null() {
            let items = d["tool_calls"].as_array().context("invalid tool calls")?;
            ensure!(
                !self.text_only || items.is_empty(),
                if self.side {
                    "side tool call discarded"
                } else {
                    "tool call on a text-only channel"
                }
            );
            for (i, item) in items.iter().enumerate() {
                let n = if stream {
                    usize::try_from(item["index"].as_u64().context("missing call index")?)?
                } else {
                    ensure!(
                        item.get("index").is_none_or(|v| v == i),
                        "changed call index"
                    );
                    i
                };
                let f = &item["function"];
                ensure!(
                    item.get("type").is_none_or(|t| t == "function") && f.is_object(),
                    "invalid tool channel"
                );
                if let Some(call) = out.reply.calls.get(&n) {
                    ensure!(
                        item.get("id").is_none_or(|v| v == &call.id) && f["name"].is_null(),
                        "changed tool id or name"
                    );
                } else {
                    out.apply(Event::ToolBegin(
                        n,
                        item["id"].as_str().context("missing tool id")?,
                        f["name"].as_str().context("missing tool name")?,
                    ))?;
                }
                out.apply(Event::Arguments(n, optional(&f["arguments"])?))?;
            }
        }
        if !c["finish_reason"].is_null() {
            let reason = c["finish_reason"]
                .as_str()
                .context("invalid finish reason")?;
            ensure!(!reason.is_empty(), "empty finish reason");
            out.reply.finish = reason.into();
        }
        Ok(())
    }
    pub fn push(&mut self, chunk: &[u8], sse: bool, ms: u64) -> Result<()> {
        let result = self.consume(chunk, sse, ms);
        if result.is_err() {
            self.fail();
        }
        result
    }
    fn consume(&mut self, chunk: &[u8], sse: bool, ms: u64) -> Result<()> {
        ensure!(
            self.output.state == output::State::Open,
            "generation already closed"
        );
        self.total = self.total.saturating_add(chunk.len());
        ensure!(self.total <= 16 << 20, "response too large");
        if !sse {
            self.buf.extend(chunk);
            return Ok(());
        }
        for &b in chunk {
            if b != b'\n' {
                self.buf.push(b);
                continue;
            }
            let line = std::mem::take(&mut self.buf);
            let line = std::str::from_utf8(&line)?.trim();
            if line.is_empty() || line.starts_with(':') {
                continue;
            }
            let data = line.strip_prefix("data:").context("invalid SSE")?.trim();
            if data == "[DONE]" {
                ensure!(!self.done, "duplicate stream end");
                self.done = true;
                continue;
            }
            self.event(parse(data.as_bytes())?, true)?;
            if !self.output.reply.text.is_empty() {
                self.output.reply.visible_ms.get_or_insert(ms);
            }
            if !self.output.reply.calls.is_empty() {
                self.output.reply.tool_ms.get_or_insert(ms);
            }
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn finish(self, sse: bool, recover: bool) -> Result<Reply> {
        self.finish_turn(sse, recover, false)
    }

    pub fn finish_turn(self, sse: bool, recover: bool, superseded: bool) -> Result<Reply> {
        self.finish_checked(sse, recover, superseded, |_| Ok(()))
    }

    pub(crate) fn finish_checked(
        mut self,
        sse: bool,
        recover: bool,
        superseded: bool,
        validate: impl FnOnce(&Reply) -> Result<()>,
    ) -> Result<Reply> {
        if let Err(e) = self
            .seal(sse, recover, superseded)
            .and_then(|_| validate(&self.output.reply))
        {
            self.fail();
            return Err(e);
        }
        self.output.apply(Event::End)?;
        Ok(std::mem::take(&mut self.output.reply))
    }
    fn seal(&mut self, sse: bool, recover: bool, superseded: bool) -> Result<()> {
        if sse {
            ensure!(self.done && self.buf.is_empty(), "truncated stream")
        } else {
            self.event(parse(&self.buf)?, false)?;
        }
        let r = &mut self.output.reply;
        ensure!(r.usage["completion_tokens"].is_u64(), "missing usage");
        // A length cut can contain fragments of a mutating call. Only the
        // usage is meaningful, never its arguments or visible text.
        if (recover || superseded) && r.finish == "length" {
            r.calls.clear();
            r.text.clear();
            return Ok(());
        }
        ensure!(
            if r.calls.is_empty() {
                r.finish == "stop" && !r.text.trim().is_empty()
            } else {
                r.finish == "tool_calls"
            },
            "incomplete response ({})",
            r.finish
        );

        for i in 0..r.calls.len() {
            self.output.apply(Event::ToolEnd(i))?;
            if !recover {
                ensure!(
                    parse(self.output.reply.calls[&i].arguments.as_bytes())?.is_object(),
                    "invalid tool call"
                );
            }
        }
        Ok(())
    }
}
#[test]
fn utf8_interleaved() {
    let raw = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"Ä😀\",\"tool_calls\":[{\"index\":1,\"id\":\"b\",\"function\":{\"name\":\"list_files\",\"arguments\":\"{\"}}]}}]}\r\n\r\n",
        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"a\",\"function\":{\"name\":\"git_diff\",\"arguments\":\"{}\"}},{\"index\":1,\"function\":{\"arguments\":\"}\"}}]},\"finish_reason\":\"tool_calls\"}],\"usage\":{\"completion_tokens\":22}}\n\ndata: [DONE]\n\n"
    );
    for cut in 0..raw.len() {
        let mut d = Decoder::default();
        d.push(&raw.as_bytes()[..cut], true, 0).unwrap();
        d.push(&raw.as_bytes()[cut..], true, 1).unwrap();
        let r = d.finish(true, false).unwrap();
        assert_eq!(r.text, "Ä😀");
        assert_eq!(r.calls[&1].arguments, "{}");
    }
    let mut d = Decoder::default();
    d.push(&raw.as_bytes()[..raw.len() - 10], true, 1).unwrap();
    assert!(d.finish(true, false).is_err());
}

#[cfg(test)]
mod ma07;
