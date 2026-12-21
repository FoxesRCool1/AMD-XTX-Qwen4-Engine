//! HTTP routes (TODO 8.1), shaped like llama-server's where clients and the bench scripts read them:
//!
//! * `POST /v1/chat/completions` — streaming (SSE) and non-streaming; `reasoning_content` apart from
//!   `content`; `timings` as llama-server reports them (`bench-endpoint` reads those).
//! * `GET /v1/models`, `GET /health`, `GET /metrics` (Prometheus text)
//! * `POST /unload`, `POST /tokenize`, `POST /detokenize`, `POST /apply-template`
//!
//! A request is rendered and tokenized here, then queued for the GPU thread ([`crate::worker::Job`]).
//! Dropping the connection cancels it.
//!
//! The client this is checked against is Qwen Code (0.29.5, OpenAI-compatible provider). What it
//! needs beyond the plain protocol: `chat_template_kwargs.enable_thinking` / `reasoning.effort`;
//! Ordinary contexts clamp `max_tokens` to the remaining room. Experimental contexts and side leases reject overflow.
//! `tool_choice: "required"` for its non-streaming JSON side queries; a streaming answer starts within
//! seconds and is kept alive while the request waits in the queue (its request timeout is 120 s and
//! every timeout is retried); the first content deltas are merged, because its stream reader takes a
//! delta that starts with everything received so far for a cumulative snapshot and cuts it.

use crate::text::{CallPart, Delta, TextStream, ToolCall, ToolTypes};
use crate::worker::{Command, Failure, GenRequest, GenStats, ImageInput, Job, Sampling, Sink};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{get, post};
use axum::{Extension, Router};
use futures_util::stream::{self, StreamExt};
use serde_json::{Value, json};
use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;
use template::ChatTemplate;
use tokenizer::{TokenType, Tokenizer};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

mod defaults;
#[cfg(feature = "probe4")]
pub mod probe4;
pub use defaults::SamplingOverrides;
use defaults::*;
mod images;
pub use images::VisionApi;
mod prepare;
pub use prepare::*;
mod prompt_tokens;
use prompt_tokens::PromptTokens;
mod anthropic;
mod chat;
mod effort;
mod health;
#[cfg(feature = "decision")]
mod routing;
use health::{health, unload};
mod json_mode;
mod report;
mod slots;
use slots::slots;
mod swarm;
mod tokenize;
use report::*;
use tokenize::{apply_template, detokenize, tokenize};

/// The name the server answers with unless `--alias` gives another (any requested name is accepted).
pub const MODEL_ID: &str = "amd-engine";

#[derive(Default)]
pub struct Metrics {
    pub requests: AtomicU64,
    pub failures: AtomicU64,
    /// The client had left when the worker finished the job without an engine error.
    pub disconnected: AtomicU64,
    /// Queued or running.
    pub pending: AtomicU64,
    pub prompt_tokens: AtomicU64,
    pub cached_tokens: AtomicU64,
    pub predicted_tokens: AtomicU64,
    pub prompt_us: AtomicU64,
    pub predicted_us: AtomicU64,
    pub drafted: AtomicU64,
    pub accepted: AtomicU64,
    /// Tokens produced so far, counted as they come (`/slots`).
    pub live_tokens: AtomicU64,
}

pub struct App {
    #[cfg(feature = "decision")]
    controller: Option<routing::Controller>,
    pub tok: Tokenizer,
    pub tpl: ChatTemplate,
    prompt_tokens: Option<PromptTokens>,
    /// Image input (TODO V7): set by `main` when the server runs with `--mmproj`.
    pub vision: Option<VisionApi>,
    /// Context cells of the decoder.
    pub ctx: usize,
    /// `--reasoning-budget`: the thinking budget of a request that sends no `thinking_budget_tokens`
    /// (`None`: unlimited). Never more than three quarters of `max_tokens`, so an answer has room.
    pub reasoning_budget: Option<usize>,
    pub unload_timeout: Option<std::time::Duration>,
    /// `--no-tools-note`: a request without tools and without a system message gets one that says
    /// it has no tools.
    pub no_tools_note: bool,
    pub eog: Vec<u32>,
    /// The model's name in every response: [`MODEL_ID`], or `--alias`.
    pub model_id: String,
    thinking: Sampling,
    /// Sampling defaults from the command line.
    pub defaults: SamplingOverrides,
    /// Tokens whose text is no part of an answer (control tokens other than the thinking / tool tags).
    hidden: Vec<bool>,
    #[cfg(feature = "probe4")]
    probe_busy: Arc<AtomicBool>,
    jobs: Sender<Command>,
    // Serialize the last admission check with the unload barrier.
    asleep: std::sync::Mutex<bool>,
    /// The model sits in VRAM.
    pub loaded: Arc<AtomicBool>,
    pub load_refused: Arc<AtomicBool>,
    pub placement: Option<crate::engine_worker::placement::Report>,
    pub chunk: Arc<std::sync::atomic::AtomicU32>,
    pub batch: Arc<std::sync::atomic::AtomicU32>,
    pub resources: crate::engine_worker::resources::Shared,
    pub worker_epoch: Arc<std::sync::atomic::AtomicU64>,
    /// Permanent failure, independent of lazy loading and idle unload.
    pub stopped: Arc<AtomicBool>,
    /// A streaming request waits this long for the engine's first event (so a refused load is an HTTP
    /// status) before it answers 200 and reports everything inside the stream.
    pub stream_wait: Duration,
    pub metrics: Metrics,
    prompts: slots::Prompts,
    /// The engine's settings as `/v1/models` reports them (`meta.engine`), for the benchmark's
    /// environment block (TODO B1). Set by `main`.
    pub config: Value,
    started: u64,
    instance_id: String,
    next_id: AtomicU64,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl App {
    /// Spans of rendered prompts that came from the tokenizer's span cache / were tokenized (for
    /// tests; `None` without the cache).
    #[doc(hidden)]
    pub fn prompt_span_counts(&self) -> Option<(u64, u64)> {
        let c = self.prompt_tokens.as_ref()?;
        Some((
            c.hits.load(Ordering::Relaxed),
            c.misses.load(Ordering::Relaxed),
        ))
    }

    pub fn new(
        m: &model::gguf::Model,
        ctx: usize,
        jobs: Sender<Command>,
        loaded: Arc<AtomicBool>,
    ) -> Result<App, String> {
        let tok = Tokenizer::from_gguf(m)?;
        let prompt_tokens = PromptTokens::new(&tok);
        let tpl = ChatTemplate::from_gguf(m)?;
        let id = |s: &str| tok.token_id(s).ok_or(format!("no token {s}"));
        let eog = vec![id("<|im_end|>")?, id("<|endoftext|>")?];
        const SHOWN: [&str; 4] = ["<think>", "</think>", "<tool_call>", "</tool_call>"];
        let hidden = (0..tok.tokens.len())
            .map(|i| tok.types[i] == TokenType::Control && !SHOWN.contains(&tok.tokens[i].as_str()))
            .collect();
        Ok(App {
            #[cfg(feature = "decision")]
            controller: None,
            tok,
            tpl,
            prompt_tokens,
            vision: None,
            ctx,
            reasoning_budget: None,
            unload_timeout: None,
            no_tools_note: false,
            eog,
            model_id: MODEL_ID.into(),
            thinking: thinking_defaults(m),
            defaults: SamplingOverrides::default(),
            hidden,
            #[cfg(feature = "probe4")]
            probe_busy: Default::default(),
            jobs,
            asleep: Default::default(),
            loaded,
            load_refused: Default::default(),
            placement: None,
            chunk: Default::default(),
            batch: Default::default(),
            resources: Default::default(),
            worker_epoch: Default::default(),
            stopped: Arc::default(),
            stream_wait: Duration::from_secs(3),
            metrics: Metrics::default(),
            prompts: Default::default(),
            config: json!({}),
            started: now(),
            // The public "created" field has only second resolution.
            instance_id: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
                .to_string(),
            next_id: AtomicU64::new(0),
        })
    }

    /// Keep token boundaries through chat parsing, including speculative groups.
    fn visible<'a>(&'a self, toks: &'a [u32]) -> impl Iterator<Item = u32> + 'a {
        toks.iter()
            .copied()
            .take_while(|t| !self.eog.contains(t))
            .filter(|&t| !self.hidden[t as usize])
    }
}

// Shared across the POST routes. Keep a permit through preparation, queueing and
// generation, even if a streaming client gets headers early or disconnects.
type Admission = Arc<tokio::sync::OwnedSemaphorePermit>;
const MAX_PENDING: usize = 8;

async fn admit(
    State(slots): State<Arc<tokio::sync::Semaphore>>,
    mut request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let Ok(slot) = slots.try_acquire_owned() else {
        let mut r = if request.uri().path().starts_with("/v1/messages") {
            anthropic::error(StatusCode::SERVICE_UNAVAILABLE, "request queue full")
        } else {
            ApiError::from(Failure::Unavailable("request queue full".into())).into_response()
        };
        r.headers_mut().insert(
            axum::http::header::RETRY_AFTER,
            axum::http::HeaderValue::from_static("1"),
        );
        return r;
    };
    let slot = Arc::new(slot);
    request.extensions_mut().insert(slot.clone());
    let response = next.run(request).await;
    drop(slot);
    response
}

async fn chat(
    State(app): State<Arc<App>>,
    Extension(slot): Extension<Admission>,
    body: Bytes,
) -> Response {
    chat::respond(app, slot, body, false).await
}

pub fn router(app: Arc<App>) -> Router {
    let controls = Arc::new(tokio::sync::Semaphore::new(1));
    let control = Router::new()
        .route("/sleep", post(health::sleep))
        .route("/resume", post(health::resume))
        .route("/unload", post(unload))
        .route_layer(axum::middleware::from_fn_with_state(controls, admit));
    Router::new()
        .route("/v1/chat/completions", post(chat))
        .route("/chat/completions", post(chat))
        .route("/v1/messages", post(anthropic::messages))
        .route("/v1/messages/count_tokens", post(anthropic::count_tokens))
        .route("/tokenize", post(tokenize))
        .route("/detokenize", post(detokenize))
        .route("/apply-template", post(apply_template))
        .route_layer(axum::middleware::from_fn_with_state(
            Arc::new(tokio::sync::Semaphore::new(MAX_PENDING)),
            admit,
        ))
        .merge(control)
        .route("/slots", get(slots))
        .route("/v1/models", get(models))
        .route("/models", get(models))
        .route("/health", get(health))
        // llama-swap's preload asks for "/" after /health; it only starts the process, the first
        // chat request loads the model
        .route("/", get(health))
        .route("/metrics", get(metrics))
        // a full context of text is a few MB of JSON; tool results are escaped on top
        .layer(DefaultBodyLimit::max(64 << 20))
        .with_state(app)
}

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    kind: &'static str,
    msg: String,
}

impl ApiError {
    fn bad(msg: impl Into<String>) -> ApiError {
        ApiError {
            status: StatusCode::BAD_REQUEST,
            kind: "invalid_request_error",
            msg: msg.into(),
        }
    }

    fn body(&self) -> Value {
        json!({"error": {"code": self.status.as_u16(), "message": self.msg, "type": self.kind}})
    }
}

impl From<Failure> for ApiError {
    fn from(f: Failure) -> ApiError {
        match f {
            Failure::SideCheckpoint(msg) => ApiError {
                status: StatusCode::SERVICE_UNAVAILABLE,
                kind: "side_checkpoint_unavailable",
                msg,
            },
            Failure::Unavailable(msg) => ApiError {
                status: StatusCode::SERVICE_UNAVAILABLE,
                kind: "unavailable_error",
                msg,
            },
            Failure::Internal(msg) => ApiError {
                status: StatusCode::INTERNAL_SERVER_ERROR,
                kind: "server_error",
                msg,
            },
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(self.body())).into_response()
    }
}

fn parse(body: &Bytes) -> Result<Value, ApiError> {
    let v: Value =
        serde_json::from_slice(body).map_err(|e| ApiError::bad(format!("invalid JSON: {e}")))?;
    if !v.is_object() {
        return Err(ApiError::bad("the request body must be a JSON object"));
    }
    Ok(v)
}

async fn models(State(app): State<Arc<App>>) -> Json<Value> {
    // Listing models must not commit a lazy server to a chunk before it sees the GPU.
    let mut config = app.config.clone();
    config["worker_epoch"] = json!(app.worker_epoch.load(Ordering::Acquire));
    if app.loaded.load(Ordering::Acquire)
        && let Some(resources) = app.resources.lock().unwrap().as_ref()
    {
        config["resources"] = resources.snapshot();
        if config["solo_policy"] == "auto"
            && config["resources"]["solo_verify_columns"] == engine::decode::MAX_VERIFY_COLS
        {
            let depth = engine::spec::Depth::XTX_SOLO;
            config["spec_depth"] = json!(depth.drafts());
            config["margins"] = json!(depth.margins());
            config["draft_bridge"] = json!(true);
            config["full_two"] = json!("wide");
            config["copy_policy"] = json!("long");
        }
    }
    if let Some(slot) = &app.placement
        && app.loaded.load(Ordering::Acquire)
    {
        let plan = slot.lock().unwrap().clone();
        config["host_expert_layers"] = json!(plan["layers"].as_array().map(Vec::len));
        config["host_cache_budget_bytes"] = plan["buffers"]["cache_target"].clone();
        config["park_budget_bytes"] = plan["buffers"]["park_target"].clone();
        if config["park_budget_bytes"] == 0 {
            config["park"] = json!(0);
        }
        config["kv_hot"] = plan["hot"].clone();
        config["placement"] = plan;
    }
    prefill_layout(&app, &mut config);
    Json(json!({
        "object": "list",
        "data": [{
            "id": app.model_id,
            "object": "model",
            "created": app.started,
            "owned_by": "amd-engine",
            "meta": {"instance_id":app.instance_id,"n_ctx": app.ctx, "n_vocab": app.tok.tokens.len(), "engine": config},
        }],
    }))
}
