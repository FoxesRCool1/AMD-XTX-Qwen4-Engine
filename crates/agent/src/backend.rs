//! Session binding and harness policy. Transports never consult live job state.
use super::*;
use adapter::{EventDecoder, ModelAdapter, Plan, PreparedInput, Turn};
use inference::{Failure, Lifecycle, Power, TokenCounter};
pub(crate) use registry::Format;
use registry::Registry;
use transport::{GenerationHandle, InferenceBackend, PreparedRequest, Transport};
#[cfg(test)]
use wire::Decoder;
use wire::Reply;
mod adapter;
mod capabilities;
mod controller;
#[cfg(test)]
mod fixtures;
mod handoff;
pub(crate) use handoff::Selection;
mod local;
#[cfg(test)]
mod ma08;
mod performance;
mod prefix;
mod probe;
mod registry;
mod rollout;
pub(crate) use registry::profiles;
pub(crate) use rollout::Render;
pub(crate) mod resources;
mod transport;
mod verification;
pub(crate) use prefix::Prefix;

#[derive(Clone)]
pub struct Session<A> {
    transport: Transport,
    adapter: A,
}
pub type Backend = Session<Registry>;

pub(crate) fn chat_model(config: &Value) -> &str {
    config["chat_model"].as_str().unwrap_or("amd-engine")
}

impl Backend {
    #[cfg(test)]
    fn fixture(router: axum::Router) -> Self {
        Self::new(Transport::Native(router), Registry::fixed(Format::Engine))
    }
    pub fn http_adapter(port: u16, format: Option<Format>) -> Self {
        let mut backend = Self::http(port);
        backend.adapter.explicit = format;
        backend
    }
    pub fn http(port: u16) -> Self {
        Self::new(Transport::Http(port), Registry::default())
    }
    pub fn replay(script: replay::ReplayBackend) -> Self {
        let adapter = Registry::recording(Format::Engine, &script.config());
        Self::new(Transport::Replay(script), adapter)
    }
    #[cfg(any(test, feature = "native"))]
    pub fn native(router: axum::Router) -> Self {
        Self::new(Transport::Native(router), Registry::default())
    }

    pub async fn config(&self) -> Result<Value> {
        // Serialize the GET as well as the update. A slow old listing
        // must never replace a newer epoch observed by another clone.
        let _guard = self.adapter.refresh.lock().await;
        let mut model = self
            .transport
            .inspect()
            .await
            .inspect_err(|e| {
                if Failure::classify(e) == Some(Failure::InvalidOutput) {
                    self.adapter.revoke();
                }
            })?
            .model;
        if self.is_replay() {
            if self.adapter.no_tools {
                model["text_only"] = json!(true);
            }
            return Ok(model);
        }
        self.adapter.inspect(&self.transport, model).await
    }
    pub(crate) fn check_usage(&self, reported: Option<u64>, expected: usize) -> Result<()> {
        if let Some(n) = reported
            && n != expected as u64
        {
            let profile = self.adapter.profile()?;
            if profile.caps.estimated() && !self.is_replay() && n <= profile.caps.sequence_limit() {
                profile.discrepancy.fetch_max(
                    n.saturating_sub(expected as u64),
                    std::sync::atomic::Ordering::Relaxed,
                );
                return Ok(());
            }
            self.adapter.revoke();
            return Err(Failure::InvalidOutput
                .diagnostic("template or tokenizer changed during generation"));
        }
        Ok(())
    }

    pub(crate) fn plan(&self, c: &Value, requested: u64, reference: bool) -> Result<budget::Plan> {
        let profile = self.adapter.profile()?;
        ensure!(
            c.get("fingerprint")
                .is_none_or(|f| f == &profile.fingerprint),
            Failure::InvalidTemplate
        );
        budget::Plan::new(
            c,
            requested,
            reference,
            profile
                .discrepancy
                .load(std::sync::atomic::Ordering::Relaxed),
        )
    }

    pub(crate) fn restrict_tools(&mut self, disabled: bool) {
        self.adapter.no_tools = disabled;
    }

    pub async fn preview(&self, req: &Value) -> Result<Value> {
        let input = self.prepare(req)?;
        self.preview_prepared(&input.body).await
    }

    async fn preview_prepared(&self, body: &Value) -> Result<Value> {
        let preview = self.transport.json("/apply-template", body).await?;
        if body["chat_template_kwargs"]["native_qwen4"] == true {
            ensure!(
                preview["segments"].is_array(),
                Failure::InvalidTemplate.diagnostic("missing Qwen4 prompt segments")
            );
        }
        Ok(preview)
    }
    /// Read-only checks. A successful health read does not prove a generation will fit.
    pub async fn probe(&self) -> Result<Value> {
        let mut config = self.config().await?;
        config["availability"] = if self.is_replay() {
            json!({"state":"replay","inference":"untested"})
        } else {
            let health = tokio::time::timeout(
                std::time::Duration::from_secs(1),
                self.transport.json("/health", &Value::Null),
            )
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
            availability(&health)
        };
        Ok(config)
    }
    pub async fn tokens(&self, req: &Value) -> Result<Vec<u32>> {
        self.token_ids(req, None).await
    }

    pub fn is_native(&self) -> bool {
        match self.transport {
            #[cfg(any(test, feature = "native"))]
            Transport::Native(_) => true,
            _ => false,
        }
    }
    pub async fn warm(&self, req: &Value) -> Result<()> {
        ensure!(self.is_native(), "not a local worker");
        let input = self.prepare(req)?;
        let result = self
            .transport
            .json("/v1/chat/completions", &input.body)
            .await?;
        ensure!(
            result["usage"]["completion_tokens"]
                .as_u64()
                .is_some_and(|n| n <= 1),
            "warm-up failed"
        );
        Ok(())
    }
}

impl Lifecycle for Backend {
    type Health = Value;
    async fn set_power(&self, power: Power) -> Result<Value> {
        if !self.is_native() {
            return Err(Failure::MissingCapability.into());
        }
        let path = match power {
            Power::Sleep => "/sleep",
            Power::Wake => "/resume",
        };
        self.transport.json(path, &json!({})).await?;
        self.transport.json("/health", &Value::Null).await
    }
}

impl<A> Session<A> {
    fn new(transport: Transport, adapter: A) -> Self {
        Self { transport, adapter }
    }
    pub fn is_replay(&self) -> bool {
        matches!(self.transport, Transport::Replay(_))
    }
    pub fn is_http(&self) -> bool {
        matches!(self.transport, Transport::Http(_))
    }
}

impl<A: ModelAdapter> Session<A> {
    fn prepare<'a>(&self, req: &'a Value) -> Result<PreparedInput<'a>> {
        let array = |key: &str| match req.get(key) {
            None | Some(Value::Null) => Ok(&[][..]),
            Some(Value::Array(items)) => Ok(items.as_slice()),
            _ => Err(Failure::InvalidTemplate),
        };
        let turn = Turn {
            messages: array("messages")?,
            tools: array("tools")?,
        };
        let plan = Plan {
            original: req,
            stream: req["stream"] == true,
        };
        self.adapter.prepare(turn, plan)
    }

    async fn start<'a>(&mut self, req: &'a Value) -> Result<GenerationHandle<'a, A::Decoder>> {
        let id = req["metadata"]["request_id"].as_str();
        let input = self.prepare(req)?;
        let decoder = self.adapter.decoder(id, req)?;
        self.transport
            .start(PreparedRequest {
                input,
                decoder,
                adapter: self.adapter.id(),
                id,
            })
            .await
    }

    pub async fn complete(&mut self, req: &Value) -> Result<Reply> {
        self.complete_turn(req, false, None).await
    }
    pub async fn complete_turn(
        &mut self,
        req: &Value,
        recover: bool,
        admission: Option<tokio::sync::watch::Sender<bool>>,
    ) -> Result<Reply> {
        self.generate(req, recover, admission, req.get("h20_side").is_some())
            .await
    }
    pub(crate) async fn complete_side(&mut self, req: &Value) -> Result<Reply> {
        self.generate(req, false, None, true).await
    }
    async fn generate(
        &mut self,
        req: &Value,
        recover: bool,
        admission: Option<tokio::sync::watch::Sender<bool>>,
        side: bool,
    ) -> Result<Reply> {
        let meta = &req["metadata"];
        let public = meta["closing"] != true;
        let adapter = self.adapter.id();
        let mut generation = self.start(req).await?;
        debug_assert_eq!(generation.adapter, adapter);
        debug_assert_eq!(generation.id, meta["request_id"].as_str());
        if generation.live()
            && let Some(admit) = admission
        {
            admit.send_replace(true);
        }
        let event = if side && generation.live() {
            "side_text"
        } else {
            "text"
        };
        let mut sent = false;
        while let Some(delta) = generation.next().await? {
            if public && !recover && !delta.is_empty() {
                events::emit(meta, event, || json!(delta)).await;
                sent = true;
            }
        }
        // Account for a discarded generation before replanning on the new input.
        let superseded = generation.live() && !side && public && live::stale();
        let reply = generation.finish(recover, superseded)?;
        if public && !sent && !reply.text.is_empty() {
            events::emit(meta, event, || json!(reply.text)).await;
        }
        Ok(reply)
    }
}

pub(super) fn availability(h: &Value) -> Value {
    let loaded = h["loaded"].as_bool();
    let pending = h["pending"].as_u64();
    let state = match (h["status"].as_str(), loaded, pending) {
        (Some("stopped"), _, _) => "stopped",
        (Some("ok"), Some(loaded), Some(pending))
            if ["asleep", "load_refused"]
                .iter()
                .all(|k| h.get(k).is_none_or(Value::is_boolean)) =>
        {
            if h["asleep"] == true {
                "asleep"
            } else if pending > 0 {
                "busy"
            } else if loaded {
                "loaded"
            } else if h["load_refused"] == true {
                "load refused"
            } else {
                "unloaded"
            }
        }
        _ => "unknown",
    };
    json!({"state":state,"loaded":loaded,"pending":pending,"inference":"untested"})
}

#[tokio::test]
async fn separated() {
    let rig = |s| {
        Backend::replay([json!({"choices":[{"message":{"content":s},"finish_reason":"stop"}],"usage":{"completion_tokens":1}})].into())
    };
    let (mut a, mut b) = (rig("a"), rig("b"));
    let (a, b) = tokio::join!(a.complete(&Value::Null), b.complete(&Value::Null));
    assert_eq!((a.unwrap().text, b.unwrap().text), ("a".into(), "b".into()));
    for code in [400, 429, 503] {
        let router = axum::Router::new()
            .fallback(move || async move { axum::http::StatusCode::from_u16(code).unwrap() });
        assert!(
            Backend::fixture(router)
                .complete(&Value::Null)
                .await
                .is_err()
        );
    }
}
#[cfg(all(test, feature = "native"))]
mod parity;

#[tokio::test]
async fn server_diagnostics_survive_http_and_stream_errors() {
    let router = axum::Router::new().fallback(|| async {
        (
            axum::http::StatusCode::BAD_REQUEST,
            r#"{"error":{"message":"context too large"}}"#,
        )
    });
    let err = Backend::native(router)
        .config()
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("400") && err.contains("context too large"));
    let mut decoder = Decoder::default();
    let err = decoder
        .push(
            b"data: {\"error\":{\"message\":\"worker asleep\"}}\n\n",
            true,
            0,
        )
        .unwrap_err();
    assert!(err.to_string().contains("worker asleep"));
}

#[tokio::test]
async fn overload_retains_the_original_diagnostic_and_a_type() {
    let router = axum::Router::new()
        .fallback(|| async { (axum::http::StatusCode::TOO_MANY_REQUESTS, "queue full") });
    let err = Backend::fixture(router)
        .complete(&Value::Null)
        .await
        .err()
        .unwrap();
    assert!(err.to_string().contains("queue full"));
    assert_eq!(Failure::classify(&err), Some(Failure::Overloaded));
}

#[cfg(test)]
mod contracts;

#[cfg(test)]
mod registration_tests;

#[cfg(test)]
mod capability_tests;

#[cfg(test)]
mod ma12;
