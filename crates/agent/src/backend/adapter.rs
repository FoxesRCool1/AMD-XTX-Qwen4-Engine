//! Compatibility adapter for the existing structured chat contract. The server owns
//! the template. The caller retains messages, metadata and tool authorization.
use super::*;
use std::borrow::Cow;

pub struct Turn<'a> {
    pub messages: &'a [Value],
    pub tools: &'a [Value],
}

pub struct Plan<'a> {
    // Includes H20 and sampling extensions during the incremental migration.
    pub original: &'a Value,
    pub stream: bool,
}

pub struct PreparedInput<'a> {
    pub body: Cow<'a, Value>,
    pub stream: bool,
}

pub trait EventDecoder {
    fn fail(&mut self);
    fn text(&self) -> &str;
    fn push(&mut self, bytes: &[u8], stream: bool, ms: u64) -> Result<()>;
    fn finish(self, stream: bool, recover: bool, superseded: bool) -> Result<Reply>;
}

pub trait ModelAdapter {
    type Decoder: EventDecoder;
    fn id(&self) -> &'static str;
    fn prepare<'a>(&self, turn: Turn<'a>, plan: Plan<'a>) -> Result<PreparedInput<'a>>;
    fn decoder(&self, request: Option<&str>, req: &Value) -> Result<Self::Decoder>;
}

impl ModelAdapter for Registry {
    type Decoder = verification::Checked;
    fn id(&self) -> &'static str {
        self.profile().map_or("unbound", |p| p.format.id())
    }

    fn prepare<'a>(&self, turn: Turn<'a>, plan: Plan<'a>) -> Result<PreparedInput<'a>> {
        let profile = self.profile()?;
        if turn.messages.iter().any(|m| {
            !matches!(
                m["role"].as_str(),
                Some("system" | "assistant" | "user" | "tool")
            )
        }) || turn.tools.iter().any(|t| !t.is_object())
            || ["prompt", "input_ids", "chat_template", "segments"]
                .iter()
                .any(|k| plan.original.get(k).is_some())
        {
            return Err(Failure::InvalidTemplate.into());
        }
        let caps = &profile.caps;
        if turn.messages.iter().any(|m| m["role"] == "system") {
            caps.require("system")?;
        }
        caps.check_output(plan.original)?;
        for (field, feature) in [
            ("native_checkpoint", "checkpoint"),
            ("h20_side", "fork"),
            ("swarm_pair", "batching"),
        ] {
            if plan.original.get(field).is_some() {
                caps.require(feature)?;
            }
        }
        if plan.stream {
            caps.require("streaming")?;
        }
        if !turn.tools.is_empty()
            || turn
                .messages
                .iter()
                .any(|m| m["role"] == "tool" || !m["tool_calls"].is_null())
        {
            ensure!(
                !self.no_tools && caps.tools(),
                Failure::MissingCapability
                    .diagnostic("text-only session cannot represent tool calls or results")
            );
        }
        if image_parts(turn.messages).next().is_some() {
            caps.require("images")?;
        }
        tools::schema::projection(turn.tools)
            .map_err(|e| Failure::InvalidTemplate.diagnostic(e.to_string()))?;
        let body = match profile.format {
            Format::Engine => {
                if plan.original.get("model").is_some() && plan.original["model"] != profile.model {
                    return Err(Failure::InvalidTemplate.diagnostic("wrong model for this session"));
                }
                let kwargs = &plan.original["chat_template_kwargs"];
                if kwargs["native_qwen4"] == true {
                    caps.require("native_qwen4")?;
                }
                self.render.engine(plan.original, || {
                    // The common case already owns these arrays. Keep that
                    // allocation and only copy if the projection changes.
                    let mut body = Cow::Borrowed(plan.original);
                    for (field, values) in [("messages", turn.messages), ("tools", turn.tools)] {
                        let given = plan.original[field]
                            .as_array()
                            .map_or(&[][..], Vec::as_slice);
                        if !std::ptr::eq(given, values) && given != values {
                            body.to_mut()[field] = json!(values);
                        }
                    }
                    if self.render == Render::Adapter
                        && caps.native_qwen4()
                        && kwargs["native_qwen4"].is_null()
                    {
                        ensure!(
                            kwargs.is_null() || kwargs.is_object(),
                            Failure::InvalidTemplate
                        );
                        body.to_mut()["chat_template_kwargs"]["native_qwen4"] = json!(true);
                    }
                    Ok(body)
                })?
            }
            Format::Messages => {
                ensure!(
                    turn.tools.is_empty() && turn.messages.iter().all(text_message),
                    Failure::MissingCapability.diagnostic(
                        "text-only chat cannot represent tool calls, results or images"
                    )
                );
                ensure!(
                    [
                        "reasoning_effort",
                        "thinking_budget_tokens",
                        "h20_side",
                        "native_checkpoint",
                        "swarm_pair"
                    ]
                    .iter()
                    .all(|k| plan.original.get(k).is_none()),
                    Failure::MissingCapability
                        .diagnostic("unsupported engine option for text-only chat")
                );
                let mut request = json!({"model":profile.model,"messages":turn.messages});
                for key in [
                    "response_format",
                    "max_tokens",
                    "temperature",
                    "seed",
                    "stream",
                    "stream_options",
                ] {
                    if let Some(value) = plan.original.get(key) {
                        request[key] = value.clone();
                    }
                }
                Cow::Owned(request)
            }
            #[cfg(test)]
            format => Cow::Owned(super::fixtures::render(format, turn)?),
        };
        Ok(PreparedInput {
            body,
            stream: plan.stream,
        })
    }

    fn decoder(&self, id: Option<&str>, req: &Value) -> Result<Self::Decoder> {
        Ok(verification::Checked::new(
            self.profile()?,
            self.no_tools,
            id,
            req,
        ))
    }
}

fn text_message(m: &Value) -> bool {
    m["role"] != "tool"
        && m["tool_calls"].is_null()
        && (m["content"].is_string()
            || m["content"].as_array().is_some_and(|a| {
                a.iter()
                    .all(|p| p["type"] == "text" && p["text"].is_string())
            }))
}

impl EventDecoder for wire::Decoder {
    fn fail(&mut self) {
        self.fail();
    }
    fn text(&self) -> &str {
        self.text()
    }
    fn push(&mut self, bytes: &[u8], stream: bool, ms: u64) -> Result<()> {
        self.push(bytes, stream, ms)
    }
    fn finish(self, stream: bool, recover: bool, superseded: bool) -> Result<Reply> {
        self.finish_turn(stream, recover, superseded)
    }
}

impl TokenCounter for Backend {
    type Input = Value;
    type Prefix = Prefix;
    async fn token_ids(&self, req: &Value, prefix: Option<&mut Prefix>) -> Result<Vec<u32>> {
        #[cfg(test)]
        if !matches!(
            self.adapter.profile()?.format,
            Format::Engine | Format::Messages
        ) {
            let input = self.prepare(req)?;
            return super::fixtures::tokens(self.adapter.profile()?.format, &input.body);
        }
        if self.is_replay() {
            return Ok(req.to_string().bytes().map(u32::from).collect());
        }
        let input = self.prepare(req)?;
        let prefix = prefix.filter(|_| req["cache_prompt"] != false);
        // Without prefix reuse, let the server count the structured request
        // directly. This also expands all real image grids in their true order.
        if input.body["chat_template_kwargs"]["native_qwen4"] == true
            && (prefix.is_none()
                || image_parts(req["messages"].as_array().context("missing messages")?)
                    .next()
                    .is_some())
        {
            return self.transport.tokenize(&input.body).await;
        }
        let rendered = self.preview_prepared(&input.body).await?;
        self.rendered_tokens(req, &rendered, prefix).await
    }
}
impl Backend {
    pub(crate) async fn rendered_tokens(
        &self,
        req: &Value,
        rendered: &Value,
        prefix: Option<&mut Prefix>,
    ) -> Result<Vec<u32>> {
        let text = rendered["prompt"]
            .as_str()
            .ok_or_else(|| Failure::InvalidTemplate.diagnostic("missing prompt"))?;
        if let Some(segments) = rendered.get("segments")
            && self.adapter.profile()?.caps.native_qwen4()
        {
            if !rendered["image_tokens"].is_null() {
                return self.transport.tokenize(&self.prepare(req)?.body).await;
            }
            if let Some(cache) = prefix {
                let cuts = Vec::deserialize(segments).map_err(|_| Failure::InvalidTemplate)?;
                return cache.segmented(self, text, cuts).await;
            }
            return self
                .transport
                .tokenize(&json!({"content":text,"segments":segments}))
                .await;
        }
        if rendered["image_tokens"].is_null()
            && let Some(cache) = prefix
        {
            return cache.tokenize(self, text).await;
        }
        let mut ids = self.transport.encode(text).await?;
        // /apply-template reports the aggregate grid size. With one
        // unambiguous pad we can also place its cells at the true offset.
        let extra = rendered["image_tokens"].as_u64().unwrap_or_default() as usize;
        ensure!(extra <= 262144, "image budget");
        if extra > 0 {
            let images =
                image_parts(req["messages"].as_array().context("missing messages")?).count();
            ensure!(images > 0 && extra >= images, "invalid image count");
            if images == 1 && extra > 1 {
                let pad = self
                    .transport
                    .json(
                        "/tokenize",
                        &json!({"content":"<|image_pad|>","parse_special":true}),
                    )
                    .await?;
                let token: Vec<u32> = serde_json::from_value(pad["tokens"].clone())?;
                if let [pad] = token.as_slice()
                    && expand_image(&mut ids, *pad, extra)
                {
                    return Ok(ids);
                }
            }
            // Typed pad text or several images with unknown individual
            // sizes. Keep the exact length and flag the prefix estimate.
            ids.resize(ids.len() + extra - images, u32::MAX);
        }
        Ok(ids)
    }
}
fn image_parts(messages: &[Value]) -> impl Iterator<Item = &Value> {
    messages
        .iter()
        .flat_map(|m| m["content"].as_array().into_iter().flatten())
        .filter(|p| p["type"] == "image_url")
}

fn expand_image(ids: &mut Vec<u32>, pad: u32, cells: usize) -> bool {
    let Some(at) = ids.iter().position(|&id| id == pad) else {
        return false;
    };
    if ids[at + 1..].contains(&pad) {
        return false;
    }
    ids.splice(at..at, std::iter::repeat_n(pad, cells - 1));
    true
}

#[test]
fn media_prefix_keeps_cell_offsets_without_expanding_typed_pads() {
    let mut ids = vec![5, 7, 9];
    assert!(expand_image(&mut ids, 7, 3));
    assert_eq!(ids, [5, 7, 7, 7, 9]);
    let mut ambiguous = vec![7, 6, 7];
    assert!(!expand_image(&mut ambiguous, 7, 3));
    assert_eq!(ambiguous, [7, 6, 7]);
}
