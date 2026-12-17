//! AMD-Engine emits one JSON data line per SSE event. Keep bytes until LF.
use super::*;
use std::collections::{BTreeMap, HashSet};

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
    pub text: String,
    pub reasoning_bytes: usize,
    pub calls: BTreeMap<usize, Call>,
    pub usage: Value,
    pub timings: Value,
    pub finish: String,
    pub visible_ms: Option<u64>,
}
#[derive(Default)]
pub struct Decoder {
    buf: Vec<u8>,
    reply: Reply,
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
    pub fn text(&self) -> &str {
        &self.reply.text
    }
    fn event(&mut self, v: Value) -> Result<()> {
        ensure!(!self.done, "failed stream");
        if v.get("error").is_some() {
            bail!("failed stream · {}", error_detail(&v, "server error"));
        }
        if let Some(id) = v["id"].as_str() {
            ensure!(self.id.get_or_insert(id.into()) == id, "mixed streams");
        }
        let r = &mut self.reply;
        if !v["usage"].is_null() {
            r.usage = v["usage"].clone();
        }
        if !v["timings"].is_null() {
            r.timings = v["timings"].clone();
        }
        let choices = v["choices"].as_array().context("missing choices")?;
        if choices.is_empty() {
            return Ok(());
        }
        let c = &choices[0];
        ensure!(
            choices.len() == 1 && r.finish.is_empty() && c["index"].as_u64().unwrap_or(0) == 0,
            "unexpected choice"
        );
        let d = c.get("delta").unwrap_or(&c["message"]);
        r.text.push_str(d["content"].as_str().unwrap_or_default());
        r.reasoning_bytes += d["reasoning_content"].as_str().unwrap_or_default().len();
        if let Some(items) = d["tool_calls"].as_array() {
            for (i, item) in items.iter().enumerate() {
                let n = if c.get("delta").is_some() {
                    item["index"].as_u64().context("missing call index")? as usize
                } else {
                    i
                };
                ensure!(n < 32, "too many calls");
                let call = r.calls.entry(n).or_default();
                if let Some(id) = item["id"].as_str() {
                    ensure!(call.id.is_empty() || call.id == id, "changed tool id");
                    call.id = id.into();
                }
                let f = &item["function"];
                call.name.push_str(f["name"].as_str().unwrap_or_default());
                call.arguments
                    .push_str(f["arguments"].as_str().unwrap_or_default());
            }
        }
        if let Some(reason) = c["finish_reason"].as_str() {
            r.finish = reason.into();
        }
        Ok(())
    }
    pub fn push(&mut self, chunk: &[u8], sse: bool, ms: u64) -> Result<()> {
        self.total += chunk.len();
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
                self.done = true;
                continue;
            }
            self.event(serde_json::from_str(data)?)?;
            if !self.reply.text.is_empty() {
                self.reply.visible_ms.get_or_insert(ms);
            }
        }
        Ok(())
    }
    pub fn finish(self, sse: bool, recover: bool) -> Result<Reply> {
        self.finish_turn(sse, recover, false)
    }

    pub fn finish_turn(mut self, sse: bool, recover: bool, superseded: bool) -> Result<Reply> {
        if sse {
            ensure!(self.done && self.buf.is_empty(), "truncated stream")
        } else {
            self.event(serde_json::from_slice(&self.buf)?)?;
        }
        let mut r = self.reply;
        ensure!(r.usage["completion_tokens"].is_u64(), "missing usage");
        // A length cut can contain fragments of a mutating call. Only the
        // usage is meaningful, never its arguments or visible text.
        if (recover || superseded) && r.finish == "length" {
            r.calls.clear();
            r.text.clear();
            return Ok(r);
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
        let mut ids = HashSet::new();
        for (i, (&n, c)) in r.calls.iter().enumerate() {
            ensure!(
                n == i
                    && !c.id.is_empty()
                    && ids.insert(&c.id)
                    && !c.name.is_empty()
                    && (recover || serde_json::from_str::<Value>(&c.arguments)?.is_object()),
                "invalid tool call"
            );
        }
        Ok(r)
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
