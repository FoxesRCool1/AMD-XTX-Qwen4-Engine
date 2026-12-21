//! From the request JSON to the prompt and the sampling parameters.

use super::*;
use std::borrow::Cow;
use template::native;
mod choice;
mod render;

pub(super) enum Prompt {
    Flat(String, Option<images::Shield>),
    Native(native::Prompt),
}

/// A chat request as the engine gets it.
pub struct Prepared {
    pub prompt: String,
    pub ids: Vec<u32>,
    /// The prompt ends inside the reasoning.
    pub thinking: bool,
    /// Thinking is on for this request (picks the sampling defaults).
    pub think_mode: bool,
    /// The prompt ends in text of the final assistant message, which the answer continues.
    pub continues: bool,
    /// The request's tools (`None`: tool calls are not parsed).
    pub tools: Option<ToolTypes>,
    /// A forced tool call: the prompt ends in `<tool_call>` + this text.
    pub call_seed: Option<String>,
    /// The request's images; their cells are in `ids`.
    pub images: Vec<ImageInput>,
    /// Actual image cells after resizing, including cached images. Also available
    /// to /apply-template, which skips tokenization and expansion.
    pub image_tokens: usize,
    /// Commit pending tokenizer spans only once the request is accepted.
    pub spans: Option<prompt_tokens::Pending>,
}

/// Renders the chat template for `req` (`messages`, `tools`, `reasoning_effort`) and tokenizes it.
pub fn prepare(app: &App, req: &Value) -> Result<Prepared, ApiError> {
    tokenize_request(app, req, true)
}

pub(super) fn tokenize_request(
    app: &App,
    req: &Value,
    generation: bool,
) -> Result<Prepared, ApiError> {
    let cache = match req.get("cache_prompt") {
        None | Some(Value::Bool(true) | Value::Null) => app.prompt_tokens.as_ref(),
        _ => None,
    };
    prepare_with(app, req, generation, |input| input.encode(&app.tok, cache))
}

pub(super) fn render_prompt(app: &App, req: &Value) -> Result<Value, ApiError> {
    let mut preview = json!({});
    let p = prepare_with(app, req, false, |input| {
        if let Prompt::Native(prompt) = input {
            preview["segments"] = json!(prompt.ends());
        }
        (Vec::new(), None)
    })?;
    preview["prompt"] = Value::String(p.prompt);
    if p.image_tokens > 0 {
        preview["image_tokens"] = json!(p.image_tokens);
    }
    Ok(preview)
}

fn prepare_with(
    app: &App,
    req: &Value,
    _generation: bool,
    encode: impl FnOnce(&Prompt) -> (Vec<u32>, Option<prompt_tokens::Pending>),
) -> Result<Prepared, ApiError> {
    let msgs = req
        .get("messages")
        .and_then(Value::as_array)
        .filter(|m| !m.is_empty())
        .ok_or_else(|| ApiError::bad("\"messages\" must be a non-empty array"))?;
    for m in msgs {
        // as llama-server (`tools/server/server-common.cpp`): the keys must be there, `null` will do
        let has = |k: &str| m.get(k).is_some();
        if m.get("role").and_then(Value::as_str) != Some("assistant") {
            if !has("content") {
                return Err(ApiError::bad(
                    "All non-assistant messages must contain 'content'",
                ));
            }
        } else if !has("content") && !has("tool_calls") {
            return Err(ApiError::bad(
                "Assistant message must contain either 'content' or 'tool_calls'!",
            ));
        }
    }
    let native = match req.pointer("/chat_template_kwargs/native_qwen4") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        _ => return Err(ApiError::bad("native_qwen4 must be a boolean")),
    };
    let mut ordered = Cow::Borrowed(msgs.as_slice());
    if native
        && msgs
            .windows(2)
            .any(|w| w[0]["role"] == "tool" && w[1]["role"] == "tool")
    {
        native::order_results(ordered.to_mut());
    }
    let msgs = &*ordered;
    let images = images::collect(app.vision.as_ref(), msgs, app.ctx)?;
    let image_tokens = images
        .iter()
        .map(|(px, _)| px.grid().tokens() as usize)
        .sum();
    let effort = effort::from_request(req)?;
    #[cfg(feature = "decision")]
    // Template previews never cause an inference or consume a queue slot.
    let effort = if _generation {
        routing::select(app, req, msgs, effort)
    } else {
        effort
    };
    let choice = req.get("tool_choice");
    let tools = match (choice.and_then(Value::as_str), req.get("tools")) {
        (Some("none"), _) | (_, None) => None,
        (_, Some(t)) if native => native::tools(t).map_err(ApiError::bad)?,
        (_, Some(t)) => Some(template::normalize_tools(t)).filter(|t| !t.is_null()),
    };
    let msgs = &*with_note(msgs, app.no_tools_note && tools.is_none());
    let cont = continuation(req, msgs)?;
    let call_seed = choice::seed(choice, tools.as_ref())?;
    // Force the opening delimiter at the generation boundary, before any free text.
    let effort = if call_seed.is_some() {
        if cont.is_some() {
            return Err(ApiError::bad(
                "forced tool calls cannot continue a partial message",
            ));
        }
        Some(template::Effort::Off)
    } else {
        effort
    };
    let (mut prompt, think_mode) =
        Prompt::render(app, msgs, tools.as_ref(), effort, native, cont.is_some())?;
    let (thinking, continues) = match cont {
        None => (think_mode, false),
        Some(part) => prompt.resume(msgs.last().unwrap(), part, think_mode)?,
    };
    if let Some(seed) = &call_seed {
        prompt.seed_call(seed);
    }
    let pads = prompt.pads(images.len());
    let (ids, spans) = encode(&prompt);
    // (`/apply-template` renders only: no ids, no cells)
    let (ids, images) = if ids.is_empty() {
        (ids, Vec::new())
    } else {
        images::expand(ids, images, &pads)?
    };
    Ok(Prepared {
        prompt: prompt.into_text(),
        ids,
        images,
        image_tokens,
        thinking,
        think_mode,
        continues,
        tools: tools.as_ref().and_then(ToolTypes::from_tools),
        call_seed,
        spans,
    })
}

/// The part of the final assistant message that the answer continues.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    Auto,
    Reasoning,
    Content,
}

/// Determine whether to continue and which part of the last turn to extend.
/// As in llama-server, a trailing assistant message implies `continue_final_message`.
fn continuation(req: &Value, msgs: &[Value]) -> Result<Option<Part>, ApiError> {
    let last = msgs.last().unwrap();
    let role = |m: &Value| m.get("role").and_then(Value::as_str).map(str::to_string);
    let assistant = role(last).as_deref() == Some("assistant");
    let want = match req.get("continue_final_message") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(Part::Auto),
        Some(Value::String(s)) if s == "content" => Some(Part::Content),
        Some(Value::String(s)) if s == "reasoning_content" => Some(Part::Reasoning),
        Some(_) => {
            return Err(ApiError::bad(
                "\"continue_final_message\" must be a boolean, \"content\" or \"reasoning_content\"",
            ));
        }
    };
    let want = match want {
        Some(w) => {
            if req.get("add_generation_prompt").and_then(Value::as_bool) != Some(false) {
                return Err(ApiError::bad(
                    "cannot set both \"add_generation_prompt\" and \"continue_final_message\" to true",
                ));
            }
            if !assistant {
                return Err(ApiError::bad(
                    "\"continue_final_message\" needs an assistant message at the end of \"messages\"",
                ));
            }
            w
        }
        None if assistant => {
            if msgs.len() >= 2 && role(&msgs[msgs.len() - 2]).as_deref() == Some("assistant") {
                return Err(ApiError::bad(
                    "cannot have 2 or more assistant messages at the end of the list",
                ));
            }
            Part::Auto
        }
        None => return Ok(None),
    };
    if last
        .get("tool_calls")
        .and_then(Value::as_array)
        .is_some_and(|c| !c.is_empty())
    {
        return Err(ApiError::bad(
            "cannot continue an assistant message that contains tool calls",
        ));
    }
    Ok(Some(want))
}

fn num(req: &Value, key: &str) -> Result<Option<f64>, ApiError> {
    match req.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .map(Some)
            .ok_or_else(|| ApiError::bad(format!("\"{key}\" must be a number"))),
    }
}

/// Everything of a chat request besides the prompt.
pub(super) struct ChatParams {
    pub(super) max_tokens: usize,
    pub(super) sampling: Sampling,
    pub(super) seed: Option<u32>,
    pub(super) stops: Vec<String>,
    pub(super) stream: bool,
    pub(super) include_usage: bool,
    pub(super) think_budget: Option<usize>,
    /// The answer is cut down to its JSON, streamed or not ([`super::json_mode`]).
    pub(super) json: bool,
}
pub(super) fn chat_params(app: &App, req: &Value, p: &Prepared) -> Result<ChatParams, ApiError> {
    if num(req, "n")?.is_some_and(|n| n != 1.0) {
        return Err(ApiError::bad("only \"n\": 1 is supported"));
    }
    let np = p.ids.len();
    if np == 0 {
        return Err(ApiError::bad("the rendered prompt is empty"));
    }
    if np >= app.ctx {
        return Err(ApiError {
            status: StatusCode::BAD_REQUEST,
            kind: "exceed_context_size_error",
            msg: format!(
                "the prompt ({np} tokens) leaves no room for output in a context of {} tokens",
                app.ctx
            ),
        });
    }
    let room = app.ctx - np;
    let mut max_tokens = room;
    for key in ["max_completion_tokens", "max_tokens", "n_predict"] {
        if let Some(n) = num(req, key)? {
            if n.fract() != 0.0 {
                return Err(ApiError::bad(format!("{key} must be a whole number")));
            }
            if n == 0.0 {
                return Err(ApiError::bad(format!("\"{key}\" must be at least 1")));
            }
            if n > 0.0 {
                // Keep best-effort limits for ordinary clients. An experimental
                // capacity run or side lease must fit its entire declared output.
                // Compare with the remainder so an oversized request cannot wrap.
                if (app.ctx > 262144
                    || app.config["experimental_seqs"] == true
                    || req.get("h20_side").is_some())
                    && n > room as f64
                {
                    return Err(ApiError {
                        status: StatusCode::BAD_REQUEST,
                        kind: "exceed_context_size_error",
                        msg: format!(
                            "prompt uses {np} of {} tokens, requested {n} output tokens, only {room} fit",
                            app.ctx
                        ),
                    });
                }
                max_tokens = room.min(n as usize);
            }
            break;
        }
    }
    let d = app.sampling_defaults(p.think_mode, p.call_seed.is_some());
    let get = |key: &str, d: f32| {
        let v = num(req, key)?.map_or(d, |v| v as f32);
        if v.is_finite() {
            Ok(v)
        } else {
            Err(ApiError::bad(format!("{key} is out of range")))
        }
    };
    let sampling = Sampling {
        temp: get("temperature", d.temp)?,
        top_p: get("top_p", d.top_p)?,
        top_k: num(req, "top_k")?.map_or(d.top_k, |v| v as i32),
        min_p: get("min_p", d.min_p)?,
        repeat: get("repeat_penalty", d.repeat)?,
        freq: get("frequency_penalty", d.freq)?,
        present: get("presence_penalty", d.present)?,
        // llama-server's field: 0 = off, -1 = the whole context; the GPU sampler sees 64 tokens
        last_n: match num(req, "repeat_last_n")? {
            Some(n) if (0.0..64.0).contains(&n) => n as u32,
            _ => d.last_n,
        },
    };
    let seed = num(req, "seed")?
        .filter(|s| *s >= 0.0)
        .map(|s| s as u64 as u32);
    let stops = match req.get("stop") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a
            .iter()
            .map(|s| s.as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| ApiError::bad("\"stop\" must be a string or an array of strings"))?,
        Some(_) => {
            return Err(ApiError::bad(
                "\"stop\" must be a string or an array of strings",
            ));
        }
    };
    Ok(ChatParams {
        max_tokens,
        sampling,
        seed,
        stops,
        stream: req.get("stream").and_then(Value::as_bool) == Some(true),
        include_usage: req
            .pointer("/stream_options/include_usage")
            .and_then(Value::as_bool)
            == Some(true),
        think_budget: think_budget(req, app.reasoning_budget, max_tokens).map_err(ApiError::bad)?,
        json: super::json_mode::wanted(req),
    })
}
