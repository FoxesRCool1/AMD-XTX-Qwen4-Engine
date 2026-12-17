//! Keep the compatibility template and native Qwen4 input separate through
//! continuation, forced tool calls, image expansion and tokenizer dispatch.
use super::*;

impl Prompt {
    pub(super) fn render(
        app: &App,
        msgs: &[Value],
        tools: Option<&Value>,
        effort: Option<template::Effort>,
        native: bool,
        continuing: bool,
    ) -> Result<(Self, bool), ApiError> {
        let history = if continuing {
            &msgs[..msgs.len() - 1]
        } else {
            msgs
        };
        if native {
            let mut p = native::open_turn(history, tools, effort).map_err(ApiError::bad)?;
            let thinking = effort != Some(template::Effort::Off);
            if !thinking && !continuing {
                p.close_thought();
            }
            return Ok((Self::Native(p), thinking));
        }

        // Include partial reply text in the shield's collision check too.
        let shield = images::Shield::of(msgs, tools);
        let mut messages = Value::Array(history.to_vec());
        let shielded;
        let tools = if let Some(sh) = &shield {
            messages = sh.value(&messages);
            shielded = tools.map(|t| sh.value(t));
            shielded.as_ref()
        } else {
            tools
        };
        let mut text = app
            .tpl
            .render(
                &template::normalize_messages(&messages),
                tools,
                effort,
                true,
            )
            .map_err(|e| ApiError::bad(format!("chat template: {e}")))?;
        let thinking = if continuing {
            let on = !text.ends_with("<think></think>");
            text.truncate(text.rfind("<think>").unwrap_or(text.len()));
            text.push_str("<think>");
            on
        } else {
            text.trim_end().ends_with("<think>")
        };
        Ok((Self::Flat(text, shield), thinking))
    }

    pub(super) fn resume(
        &mut self,
        last: &Value,
        want: Part,
        think_mode: bool,
    ) -> Result<(bool, bool), ApiError> {
        let reasoning = last.get("reasoning_content").or(last.get("reasoning"));
        let content = last.get("content");
        let has_text = |v: Option<&Value>| match v {
            Some(Value::String(s)) => !s.is_empty(),
            Some(Value::Array(parts)) => {
                let mut fields = parts.iter().filter_map(|p| p["text"].as_str());
                match self {
                    // In the compatibility format two empty fields still have a separator.
                    Self::Flat(..) => fields
                        .next()
                        .is_some_and(|s| !s.is_empty() || fields.next().is_some()),
                    Self::Native(_) => parts.iter().any(|p| {
                        p["type"] == "image_url"
                            || p.as_str()
                                .or_else(|| p["text"].as_str())
                                .is_some_and(|s| !s.is_empty())
                    }),
                }
            }
            _ => false,
        };
        let answer = match want {
            Part::Content => true,
            Part::Reasoning => false,
            Part::Auto => has_text(content) || (!has_text(reasoning) && !think_mode),
        };
        let open = match self {
            Self::Native(p) => p.resume(last, answer).map_err(ApiError::bad)?,
            Self::Flat(text, shield) => {
                let data = |v: Option<&Value>| {
                    let s = match v {
                        Some(Value::String(s)) => s.clone(),
                        Some(Value::Array(parts)) => parts
                            .iter()
                            .filter_map(|p| p.get("text").and_then(Value::as_str))
                            .collect::<Vec<_>>()
                            .join("\n\n"),
                        _ => String::new(),
                    };
                    match &shield {
                        Some(sh) => sh.text(&s),
                        None => s,
                    }
                };
                let reasoning = data(reasoning);
                text.push_str(&reasoning);
                if answer {
                    let content = data(content);
                    text.push_str("</think>");
                    text.push_str(&content);
                    !content.is_empty()
                } else {
                    !reasoning.is_empty()
                }
            }
        };
        Ok((!answer, open))
    }

    pub(super) fn seed_call(&mut self, seed: &str) {
        match self {
            Self::Native(p) => p.seed_call(seed),
            Self::Flat(text, _) => {
                text.push_str("<tool_call>");
                text.push_str(seed);
            }
        }
    }

    pub(super) fn pads(&mut self, count: usize) -> Vec<bool> {
        match self {
            Self::Native(_) => vec![true; count],
            Self::Flat(text, shield) => images::Shield::lift(shield.as_ref(), text),
        }
    }

    pub(super) fn into_text(self) -> String {
        match self {
            Self::Native(p) => p.into_text(),
            Self::Flat(text, _) => text,
        }
    }
}
