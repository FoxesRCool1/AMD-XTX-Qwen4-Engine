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
//! `max_tokens` beyond the room left is clamped, not refused (it never asks for fewer than 4,000);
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
mod json_mode;
use chat::*;
mod report;
use report::*;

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
    /// `--no-tools-note`: a request without tools and without a system message gets one that says
    /// it has no tools.
    pub no_tools_note: bool,
    pub eog: Vec<u32>,
    /// The model's name in every response: [`MODEL_ID`], or `--alias`.
    pub model_id: String,
    /// Sampling defaults from the command line.
    pub defaults: SamplingOverrides,
    /// Tokens whose text is no part of an answer (control tokens other than the thinking / tool tags).
    hidden: Vec<bool>,
    jobs: Sender<Command>,
    /// The model sits in VRAM.
    pub loaded: Arc<AtomicBool>,
    /// A streaming request waits this long for the engine's first event (so a refused load is an HTTP
    /// status) before it answers 200 and reports everything inside the stream.
    pub stream_wait: Duration,
    pub metrics: Metrics,
    /// The engine's settings as `/v1/models` reports them (`meta.engine`), for the benchmark's
    /// environment block (TODO B1). Set by `main`.
    pub config: Value,
    started: u64,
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
            tok,
            tpl,
            prompt_tokens,
            vision: None,
            ctx,
            reasoning_budget: None,
            no_tools_note: false,
            eog,
            model_id: MODEL_ID.into(),
            defaults: SamplingOverrides::default(),
            hidden,
            jobs,
            loaded,
            stream_wait: Duration::from_secs(3),
            metrics: Metrics::default(),
            config: json!({}),
            started: now(),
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
        return ApiError::from(Failure::Unavailable("request queue full".into())).into_response();
    };
    let slot = Arc::new(slot);
    request.extensions_mut().insert(slot.clone());
    let response = next.run(request).await;
    drop(slot);
    response
}

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/v1/chat/completions", post(chat))
        .route("/chat/completions", post(chat))
        .route("/v1/messages", post(anthropic::messages))
        .route("/v1/messages/count_tokens", post(anthropic::count_tokens))
        .route("/tokenize", post(tokenize))
        .route("/detokenize", post(detokenize))
        .route("/apply-template", post(apply_template))
        .route("/unload", post(unload))
        .route_layer(axum::middleware::from_fn_with_state(
            Arc::new(tokio::sync::Semaphore::new(MAX_PENDING)),
            admit,
        ))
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
    if config.get("prefill_chunk_tokens").is_some()
        && let Some(n) = engine::decode::Decoder::prefill_chunk()
    {
        config["prefill_chunk_tokens"] = json!(n);
        config["prefill_scratch_bytes"] =
            json!(engine::decode::Decoder::prefill_plan(app.ctx as u32, n).bytes());
    }
    Json(json!({
        "object": "list",
        "data": [{
            "id": app.model_id,
            "object": "model",
            "created": app.started,
            "owned_by": "amd-engine",
            "meta": {"n_ctx": app.ctx, "n_vocab": app.tok.tokens.len(), "engine": config},
        }],
    }))
}

/// llama-server's slot view, which clients poll to tell a busy server from a frozen one: one slot,
/// and `n_decoded` grows while an answer is written.
async fn slots(State(app): State<Arc<App>>) -> Json<Value> {
    let m = &app.metrics;
    Json(json!([{
        "id": 0,
        "n_ctx": app.ctx,
        "is_processing": m.pending.load(Ordering::Relaxed) > 0,
        "id_task": m.requests.load(Ordering::Relaxed),
        "next_token": [{"n_decoded": m.live_tokens.load(Ordering::Relaxed)}],
    }]))
}

/// Always 200 once the server listens: the model is loaded by the first request.
async fn health(State(app): State<Arc<App>>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "loaded": app.loaded.load(Ordering::Relaxed),
        "pending": app.metrics.pending.load(Ordering::Relaxed),
    }))
}

/// Wait for the worker to finish earlier requests and release the model. The next chat reloads it.
async fn unload(
    State(app): State<Arc<App>>,
    Extension(slot): Extension<Admission>,
) -> Result<Json<Value>, ApiError> {
    let (done, released) = tokio::sync::oneshot::channel();
    app.jobs
        .send(Command::Unload { done, _slot: slot })
        .map_err(|_| Failure::Unavailable("the engine thread is gone".into()))?;
    released
        .await
        .map_err(|_| Failure::Unavailable("the engine did not confirm unload".into()))?;
    Ok(Json(json!({"ok": true})))
}

async fn tokenize(State(app): State<Arc<App>>, body: Bytes) -> Result<Json<Value>, ApiError> {
    let req = parse(&body)?;
    let text = req
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad("\"content\" must be a string"))?;
    let special = req.get("parse_special").and_then(Value::as_bool) != Some(false);
    let ids = app.tok.encode(text, special);
    if req.get("with_pieces").and_then(Value::as_bool) == Some(true) {
        let v: Vec<Value> = ids
            .iter()
            .map(|&id| {
                let b = app.tok.token_bytes(id);
                match String::from_utf8(b) {
                    Ok(s) => json!({"id": id, "piece": s}),
                    Err(e) => json!({"id": id, "piece": e.into_bytes()}),
                }
            })
            .collect();
        return Ok(Json(json!({"tokens": v})));
    }
    Ok(Json(json!({"tokens": ids})))
}

async fn detokenize(State(app): State<Arc<App>>, body: Bytes) -> Result<Json<Value>, ApiError> {
    let req = parse(&body)?;
    let n = app.tok.tokens.len() as u64;
    let ids = req
        .get("tokens")
        .and_then(Value::as_array)
        .and_then(|a| {
            a.iter()
                .map(|t| t.as_u64().filter(|&t| t < n).map(|t| t as u32))
                .collect::<Option<Vec<u32>>>()
        })
        .ok_or_else(|| ApiError::bad("\"tokens\" must be an array of token ids"))?;
    Ok(Json(
        json!({"content": String::from_utf8_lossy(&app.tok.decode(&ids))}),
    ))
}

async fn apply_template(State(app): State<Arc<App>>, body: Bytes) -> Result<Json<Value>, ApiError> {
    let req = parse(&body)?;
    let (prompt, image_tokens) = render_prompt(&app, &req)?;
    let mut result = json!({"prompt": prompt});
    if image_tokens > 0 {
        result["image_tokens"] = json!(image_tokens);
    }
    Ok(Json(result))
}
