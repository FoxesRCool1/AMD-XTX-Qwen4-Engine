//! Loopback HTTP and the existing in-process router share the same body path.
use super::*;
use axum::{body::Body, http::Request};
use http_body_util::BodyExt;
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;
#[cfg(any(test, feature = "native"))]
use tower::ServiceExt;

#[derive(Clone)]
pub(super) enum Transport {
    Http(u16),
    #[cfg(any(test, feature = "native"))]
    Native(axum::Router),
    Replay(replay::ReplayBackend),
}

pub(super) struct Snapshot {
    pub model: Value,
}

pub(super) struct PreparedRequest<'a, D> {
    pub input: PreparedInput<'a>,
    pub decoder: D,
    pub adapter: &'static str,
    pub id: Option<&'a str>,
}

pub(super) trait InferenceBackend {
    async fn inspect(&self) -> Result<Snapshot>;
    async fn start<'a, D: EventDecoder>(
        &mut self,
        request: PreparedRequest<'a, D>,
    ) -> Result<GenerationHandle<'a, D>>;
}

impl Transport {
    async fn request(&self, path: &str, data: &Value) -> Result<Body> {
        self.send(path, data).await.map_err(transport_error)
    }

    async fn send(&self, path: &str, data: &Value) -> Result<Body> {
        let req = Request::builder()
            .method(if data.is_null() { "GET" } else { "POST" })
            .uri(path)
            .header("host", "127.0.0.1")
            .header("content-type", "application/json")
            .body(if data.is_null() {
                Body::empty()
            } else {
                Body::from(serde_json::to_vec(data)?)
            })?;
        let response = match self {
            #[cfg(any(test, feature = "native"))]
            Self::Native(router) => router.clone().oneshot(req).await?,
            Self::Http(port) => {
                let socket = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, *port))
                    .await.with_context(|| format!("Cannot connect to 127.0.0.1:{port}. Start crimson server or check --port"))?;
                let (mut client, conn) =
                    hyper::client::conn::http1::handshake(TokioIo::new(socket)).await?;
                tokio::spawn(conn);
                client.send_request(req).await?.map(Body::new)
            }
            Self::Replay(_) => return Err(Failure::MissingCapability.into()),
        };
        let status = response.status();
        if !status.is_success() {
            let bytes = axum::body::to_bytes(response.into_body(), 64 << 10)
                .await
                .unwrap_or_default();
            let text = String::from_utf8_lossy(&bytes);
            let value = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
            if path == "/health" && status.as_u16() == 503 && value["status"] == "stopped" {
                return Ok(Body::from(bytes));
            }
            let detail = if path == "/v1/models" && matches!(self, Self::Http(_)) {
                "local model listing unavailable".into()
            } else {
                wire::error_detail(&value, &text)
            };
            let kind = Failure::response(status.as_u16(), path, &value);
            let error = kind.diagnostic(format!("{status} on {path} {detail}"));
            if path == "/v1/chat/completions"
                && status.as_u16() == 400
                && kind == Failure::ContextTooLong
                && value["error"]["generated_tokens"] == 0
                && let Some(n) = value["error"]["prompt_tokens"].as_u64()
            {
                return Err(error.context(inference::RejectedPrompt(n)));
            }
            return Err(error);
        }
        Ok(response.into_body())
    }
    pub(super) async fn probe_response(&self, body: &Value) -> Result<axum::body::Bytes> {
        let response = self.request("/v1/chat/completions", body).await?;
        axum::body::to_bytes(response, 16 << 10)
            .await
            .map_err(|_| Failure::InvalidOutput.into())
    }
    pub(crate) async fn json(&self, path: &str, data: &Value) -> Result<Value> {
        let body = self.request(path, data).await?;
        let bytes = axum::body::to_bytes(body, 64 << 20)
            .await
            .map_err(|e| transport_error(e.into()))?;
        serde_json::from_slice(&bytes).map_err(|e| invalid_output(e.into()))
    }
    pub(super) async fn encode(&self, text: &str) -> Result<Vec<u32>> {
        self.tokenize(&json!({"content":text,"parse_special":true,"add_special":false}))
            .await
    }

    pub(super) async fn tokenize(&self, input: &Value) -> Result<Vec<u32>> {
        #[derive(Deserialize)]
        struct Tokens {
            tokens: Vec<u32>,
        }
        let body = self.request("/tokenize", input).await?;
        let data = axum::body::to_bytes(body, 64 << 20)
            .await
            .map_err(|e| transport_error(e.into()))?;
        Ok(serde_json::from_slice::<Tokens>(&data)
            .map_err(|e| invalid_output(e.into()))?
            .tokens)
    }
}

impl InferenceBackend for Transport {
    async fn inspect(&self) -> Result<Snapshot> {
        if let Self::Replay(script) = self {
            return Ok(Snapshot {
                model: script.config(),
            });
        }
        let v = self.json("/v1/models", &Value::Null).await?;
        let Some([model]) = v["data"].as_array().map(Vec::as_slice) else {
            return Err(Failure::InvalidOutput
                .diagnostic("expected one local model for chat format selection"));
        };
        Ok(Snapshot {
            model: model.clone(),
        })
    }
    async fn start<'a, D: EventDecoder>(
        &mut self,
        request: PreparedRequest<'a, D>,
    ) -> Result<GenerationHandle<'a, D>> {
        let start = Instant::now();
        let data = &request.input.body;
        let (source, stream) = match self {
            Self::Replay(script) => {
                #[cfg(test)]
                if let Some(ids) = data["input_ids"].as_array() {
                    ensure!(
                        ids.len() as u64 <= script.config()["seq_ctx"].as_u64().unwrap(),
                        Failure::ContextTooLong
                    );
                }
                let frames = script.start(data)?;
                let stream = frames.streaming();
                (Source::Replay(frames), stream)
            }
            _ => {
                let body = self.request("/v1/chat/completions", data).await?;
                (Source::Live(body, start), request.input.stream)
            }
        };
        Ok(GenerationHandle {
            source,
            stream,
            decoder: request.decoder,
            virtual_ms: 0,
            adapter: request.adapter,
            id: request.id,
        })
    }
}

enum Source {
    Replay(replay::Frames),
    Live(Body, Instant),
}

/// Pull one frame at a time. Dropping this handle also drops the response
/// body, including when a deadline interrupts next() or a full event feed.
/// Disconnect requests cancellation. It does not confirm worker quiescence.
#[must_use]
pub(super) struct GenerationHandle<'a, D> {
    source: Source,
    stream: bool,
    decoder: D,
    virtual_ms: u64,
    pub adapter: &'static str,
    pub id: Option<&'a str>,
}

impl<D: EventDecoder> GenerationHandle<'_, D> {
    pub fn live(&self) -> bool {
        matches!(self.source, Source::Live(..))
    }

    pub async fn next(&mut self) -> Result<Option<&str>> {
        let (ms, bytes) = match &mut self.source {
            Source::Replay(frames) => {
                let Some(frame) = frames.next().await else {
                    return Ok(None);
                };
                self.virtual_ms = frame.0;
                frame
            }
            Source::Live(body, start) => loop {
                let Some(frame) = body.frame().await else {
                    return Ok(None);
                };
                if let Ok(bytes) = frame
                    .map_err(|e| {
                        self.decoder.fail();
                        transport_error(e.into())
                    })?
                    .into_data()
                {
                    break (start.elapsed().as_millis() as u64, bytes);
                }
            },
        };
        let offset = self.decoder.text().len();
        self.decoder
            .push(&bytes, self.stream, ms)
            .map_err(invalid_output)?;
        Ok(Some(&self.decoder.text()[offset..]))
    }

    pub fn finish(self, recover: bool, superseded: bool) -> Result<Reply> {
        let simulated = !self.live() && self.stream;
        let mut reply = self
            .decoder
            .finish(self.stream, recover, superseded)
            .map_err(invalid_output)?;
        if simulated {
            if !reply.timings.is_object() {
                reply.timings = json!({});
            }
            reply.timings["total_ms"] = json!(self.virtual_ms);
        }
        Ok(reply)
    }
}

fn transport_error(err: anyhow::Error) -> anyhow::Error {
    if Failure::classify(&err).is_some() {
        err
    } else {
        Failure::Transport.diagnostic(format!("{err:#}"))
    }
}

fn invalid_output(err: anyhow::Error) -> anyhow::Error {
    if Failure::classify(&err).is_some() {
        err
    } else {
        Failure::InvalidOutput.diagnostic(err.to_string())
    }
}

impl<D: EventDecoder> inference::Cancel for GenerationHandle<'_, D> {
    fn cancel(self) -> inference::CancelState {
        if self.live() {
            inference::CancelState::Requested
        } else {
            inference::CancelState::Stopped
        }
    }
}
