//! Public, opt-in diagnostics. Never forward the internal session report wholesale.
use super::*;

#[derive(Clone)]
pub(super) struct RequestId(pub String);

pub(super) async fn identify(
    State(app): State<Arc<App>>,
    mut request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let id = format!(
        "req-{}-{:x}",
        app.instance_id,
        SERIAL.fetch_add(1, Ordering::Relaxed)
    );
    request.extensions_mut().insert(RequestId(id.clone()));
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert("x-request-id", id.parse().unwrap());
    response
}

pub(super) struct Diagnostics {
    id: RequestId,
    context: Option<Value>,
    timings: bool,
    reasoning: bool,
    cache: bool,
    pub progress: bool,
}

impl Diagnostics {
    pub fn new(
        id: RequestId,
        req: &Value,
        capacity: usize,
        prompt: usize,
        par: &ChatParams,
    ) -> Result<Self, ApiError> {
        let options = &req["crimson_options"];
        if !options.is_null() && !options.is_object() {
            return Err(ApiError::bad("crimson_options must be an object"));
        }
        let flag = |name: &str| match options.get(name) {
            None => Ok(false),
            Some(v) => v
                .as_bool()
                .ok_or_else(|| ApiError::bad(format!("crimson_options.{name} must be a boolean"))),
        };
        let context = flag("include_context")?.then(|| {
            let reduced = par.requested.is_some_and(|n| n > par.max_tokens);
            json!({"capacity":capacity, "prompt_tokens":prompt, "remaining_tokens":capacity-prompt,
                "requested_max_tokens":par.requested,"effective_max_tokens":par.max_tokens,
                "reduction_reason":reduced.then_some("context")})
        });
        Ok(Self {
            id,
            context,
            timings: flag("include_timings")?,
            reasoning: flag("include_reasoning_usage")?,
            cache: flag("include_cache_details")?,
            progress: flag("include_progress")?,
        })
    }

    pub fn attach(&self, out: &mut Value, stats: &GenStats, images: usize, reasoning: usize) {
        if self.context.is_none() && !self.timings && !self.reasoning && !self.cache {
            return;
        }
        let mut d = json!({"request_id":self.id.0});
        if let Some(context) = &self.context {
            d["context"] = context.clone();
        }
        if self.reasoning {
            d["reasoning_tokens"] = json!(reasoning);
        }
        if self.cache {
            d["cache"] = json!({"fresh_tokens":stats.prompt_n,"cached_tokens":stats.cache_n,"image_tokens":images});
        }
        if self.timings {
            let t = &out["timings"];
            for k in [
                "queue_ms",
                "ttft_ms",
                "prompt_ms",
                "prompt_per_second",
                "predicted_ms",
                "predicted_per_second",
                "total_ms",
                "draft_n",
                "draft_n_accepted",
            ] {
                d["timings"][k] = t[k].clone();
            }
            if stats.image_n > 0 {
                for k in ["image_n", "image_encoded_n", "image_ms"] {
                    d["timings"][k] = t[k].clone();
                }
            }
        }
        out["crimson"] = d;
    }
}
