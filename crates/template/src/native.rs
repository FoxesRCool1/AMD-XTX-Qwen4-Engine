//! Qwen4 chat wire format, following the pinned encoder in tools/lq2_reference.py.
//! Keep each BPE boundary even when adjacent fields have the same permissions.
//! Only the protocol can introduce control tokens.

use super::{Effort, Json, to_python_json};
use std::collections::HashMap;
use std::fmt::Write;

#[derive(Default)]
pub struct Prompt {
    text: String,
    ends: Vec<(usize, bool)>,
}

impl Prompt {
    /// Restore a template preview for token counting. Each cut is an exclusive
    /// UTF-8 byte offset and the special-token permission of the preceding span.
    pub fn from_parts(text: String, ends: Vec<(usize, bool)>) -> Result<Self, String> {
        let mut start = 0;
        for &(end, _) in &ends {
            if end <= start || !text.is_char_boundary(end) {
                return Err("segment ends must increase at UTF-8 boundaries".into());
            }
            start = end;
        }
        if start != text.len() {
            return Err("segments must cover the entire prompt".into());
        }
        Ok(Self { text, ends })
    }

    pub fn ends(&self) -> &[(usize, bool)] {
        &self.ends
    }

    fn push(&mut self, text: &str, special: bool) {
        if !text.is_empty() {
            self.text.push_str(text);
            self.ends.push((self.text.len(), special));
        }
    }

    fn data(&mut self, text: &str) {
        self.push(text, false);
    }

    fn control(&mut self, text: &str) {
        self.push(text, true);
    }

    pub fn close_thought(&mut self) {
        self.control("</think>");
    }

    /// The server extension continues the final reply without trimming or
    /// inserting separators between its text parts.
    pub fn resume(&mut self, message: &Json, content: bool) -> Result<bool, String> {
        let start = self.text.len();
        self.data(&thought(message));
        if !content {
            return Ok(self.text.len() != start);
        }
        self.close_thought();
        let start = self.text.len();
        self.content(&message["content"], false)?;
        Ok(self.text.len() != start)
    }

    pub fn seed_call(&mut self, seed: &str) {
        if let Some(body) = seed.strip_prefix('\n') {
            self.control("<tool_call>\n");
            self.data(body);
        } else {
            self.control("<tool_call>");
            self.data(seed);
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn into_text(self) -> String {
        self.text
    }

    pub fn segments(&self) -> impl Iterator<Item = (&str, bool)> {
        self.ends.iter().scan(0, |start, &(end, special)| {
            let from = std::mem::replace(start, end);
            Some((&self.text[from..end], special))
        })
    }

    fn definitions(&mut self, tools: &[Json]) {
        self.control("\n\n");
        self.control(concat!(
            "# Tools\n\nYou may call one or more functions to assist with the user query.\n\n",
            "You are provided with function signatures within <tools></tools> XML tags:\n<tools>\n"
        ));
        for tool in tools {
            let mut s = String::new();
            to_python_json(tool, None, 0, &mut s);
            self.data(&s);
            self.control("\n");
        }
        self.control("</tools>\n\nIf you choose to call a function, use exactly this format:\n");
        self.control("<tool_call>\n");
        self.data(concat!(
            "<function={function-name}>\n<parameter={parameter-name}>\n",
            "{parameter-value}\n</parameter>\n</function>\n"
        ));
        self.control("</tool_call>");
    }

    fn call(&mut self, call: &Json) -> Result<(), String> {
        let f = call.get("function").unwrap_or(call);
        let name = f["name"].as_str().ok_or("missing tool call name")?;
        let mut body = format!("<function={name}>\n");
        let parsed;
        let args = match &f["arguments"] {
            Json::Null => &Json::Null,
            Json::String(s) if s.trim().is_empty() => &Json::Null,
            Json::String(s) => {
                parsed = serde_json::from_str::<Json>(s)
                    .map_err(|e| format!("invalid tool call arguments: {e}"))?;
                &parsed
            }
            v => v,
        };
        let items = match args {
            Json::Null => &[][..],
            Json::Array(items) => items.as_slice(),
            v => std::slice::from_ref(v),
        };
        for item in items {
            for (key, value) in item.as_object().ok_or("expected tool argument object")? {
                writeln!(body, "<parameter={key}>").unwrap();
                append_value(&mut body, value);
                body.push_str("\n</parameter>\n");
            }
        }
        body.push_str("</function>\n");
        self.control("<tool_call>\n");
        self.data(&body);
        self.control("</tool_call>");
        Ok(())
    }

    fn content(&mut self, content: &Json, trim: bool) -> Result<(), String> {
        let parts = match content {
            Json::Null => return Ok(()),
            Json::Array(parts) => parts.as_slice(),
            v => std::slice::from_ref(v),
        };
        // Trim only the outer edges of historical assistant text. A media
        // part counts as content even though it has no text.
        let mut fields = Vec::with_capacity(parts.len());
        for part in parts {
            if part.is_string() || part["type"] == "text" {
                let s = part
                    .as_str()
                    .or_else(|| part["text"].as_str())
                    .ok_or("missing text")?;
                fields.push((s, false));
            } else if part["type"] == "image_url" {
                fields.push(("<|vision_start|><|image_pad|><|vision_end|>", true));
            } else {
                return Err("unsupported content in native Qwen4 input".into());
            }
        }
        if trim {
            for (s, _) in &mut fields {
                *s = s.trim_start();
                if !s.is_empty() {
                    break;
                }
            }
            for (s, _) in fields.iter_mut().rev() {
                *s = s.trim_end();
                if !s.is_empty() {
                    break;
                }
            }
        }
        for (s, special) in fields {
            self.push(s, special);
        }
        Ok(())
    }
}

fn append_value(out: &mut String, v: &Json) {
    match v {
        Json::String(s) => out.push_str(s),
        _ => to_python_json(v, None, 0, out),
    }
}

fn thought(m: &Json) -> String {
    let v = m.get("reasoning_content").unwrap_or(&m["reasoning"]);
    let mut s = String::new();
    match v {
        Json::Null => {}
        Json::Array(parts) => {
            for p in parts {
                if p.is_object() && (p["type"].is_null() || p["type"] == "text") {
                    s.push_str(p["text"].as_str().unwrap_or_default());
                } else {
                    append_value(&mut s, p);
                }
            }
        }
        _ => append_value(&mut s, v),
    }
    s
}

/// Keep complete schema objects in the caller's key order.
pub fn tools(input: &Json) -> Result<Option<Json>, String> {
    if input.is_null() {
        return Ok(None);
    }
    let mut tools = Vec::new();
    for tool in input.as_array().ok_or("expected an array of tools")? {
        if !tool.is_object() {
            return Err("expected tool object".into());
        }
        tools.push(if tool["type"] == "function" && tool.get("function").is_some() {
            tool.clone()
        } else {
            serde_json::json!({"type":"function", "function":tool.get("function").unwrap_or(tool)})
        });
    }
    Ok((!tools.is_empty()).then_some(Json::Array(tools)))
}

/// Resolve an entire run of results or leave it alone. Do this before
/// collecting image inputs so pixels and their positions move together.
pub fn order_results(messages: &mut [Json]) {
    let id = |v: &Json| match v {
        Json::String(s) => Some(s.clone()),
        Json::Number(n) => Some(n.to_string()),
        _ => None,
    };
    let mut order = HashMap::new();
    let mut i = 0;
    while i < messages.len() {
        let m = &messages[i];
        if m["role"] == "assistant" {
            order.clear();
            if let Some(calls) = m["tool_calls"].as_array() {
                for (pos, call) in calls.iter().enumerate() {
                    if let Some(key) = id(&call["id"]) {
                        order.entry(key).or_insert(pos);
                    }
                }
            }
        }
        if m["role"] != "tool" {
            i += 1;
            continue;
        }
        let start = i;
        while i < messages.len() && messages[i]["role"] == "tool" {
            i += 1;
        }
        let run = &mut messages[start..i];
        let pos = |m: &Json| {
            let key = id(m.get("tool_call_id").unwrap_or(&m["id"]))?;
            order.get(&key).copied()
        };
        if run.len() > 1 && run.iter().all(|m| pos(m).is_some()) {
            run.sort_by_cached_key(pos);
        }
    }
}

/// Render up to the open generation thought. The caller chooses whether to
/// close it immediately or append a partial reply.
pub fn open_turn(
    messages: &[Json],
    tools: Option<&Json>,
    effort: Option<Effort>,
) -> Result<Prompt, String> {
    let level = match effort.unwrap_or(Effort::High) {
        Effort::Off => "off",
        Effort::Low => "low",
        Effort::High => "high",
        Effort::XHigh => "xhigh",
    };
    let mut p = Prompt::default();
    p.control("<|im_start|>system\n");
    p.data(&format!("Reasoning effort is set to {level}."));
    if let Some(defs) = tools.and_then(Json::as_array).filter(|a| !a.is_empty()) {
        p.definitions(defs);
    }
    p.control("<|im_end|>\n");
    for m in messages {
        let role = match m["role"].as_str() {
            Some("developer" | "system") => "system",
            Some("user") => "user",
            Some("assistant") => "assistant",
            Some("tool") => "tool",
            _ => return Err("unsupported Qwen4 message role".into()),
        };
        p.control(&format!("<|im_start|>{role}\n"));
        if role == "assistant" {
            p.control("<think>");
            p.data(thought(m).trim());
            p.close_thought();
        }
        p.content(&m["content"], role == "assistant")?;
        if role == "assistant" {
            if !m["tool_calls"].is_null() {
                let calls = m["tool_calls"]
                    .as_array()
                    .ok_or("expected an array of tool calls")?;
                for call in calls {
                    p.call(call)?;
                }
            }
            p.control("<|im_end|>");
            p.control("\n");
        } else if role == "tool" {
            p.control("\n<|im_end|>\n");
        } else {
            p.control("<|im_end|>\n");
        }
    }
    p.control("<|im_start|>assistant\n");
    p.control("<think>");
    Ok(p)
}
