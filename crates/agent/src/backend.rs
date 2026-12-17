use super::*;
mod prefix;
use axum::{body::Body, http::Request};
use http_body_util::BodyExt;
use hyper_util::rt::TokioIo;
pub(crate) use prefix::Prefix;
use tokio::net::TcpStream;
#[cfg(any(test, feature = "native"))]
use tower::ServiceExt;
use wire::{Decoder, Reply};

#[derive(Clone)]
pub enum Backend {
    Http(u16),
    #[cfg(any(test, feature = "native"))]
    Native(axum::Router),
    Replay(replay::ReplayBackend),
}

impl Backend {
    async fn request(&self, path: &str, data: &Value) -> Result<Body> {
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
                    .await.with_context(|| format!("Cannot connect to 127.0.0.1:{port}. Start amd-engine-server or check --port"))?;
                let (mut client, conn) =
                    hyper::client::conn::http1::handshake(TokioIo::new(socket)).await?;
                tokio::spawn(conn);
                client.send_request(req).await?.map(Body::new)
            }
            _ => unreachable!(),
        };
        let status = response.status();
        if !status.is_success() {
            let bytes = axum::body::to_bytes(response.into_body(), 64 << 10)
                .await
                .unwrap_or_default();
            let text = String::from_utf8_lossy(&bytes);
            let value = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
            let detail = wire::error_detail(&value, &text);
            bail!("{status} on {path} {detail}");
        }
        Ok(response.into_body())
    }
    pub(crate) async fn json(&self, path: &str, data: &Value) -> Result<Value> {
        Ok(serde_json::from_slice(
            &axum::body::to_bytes(self.request(path, data).await?, 64 << 20).await?,
        )?)
    }
    pub async fn config(&self) -> Result<Value> {
        if let Self::Replay(script) = self {
            return Ok(script.config());
        }
        let v = self.json("/v1/models", &Value::Null).await?;
        let config = &v["data"][0]["meta"]["engine"];
        ensure!(config["seq_ctx"].is_u64(), "missing seq_ctx");
        let mut config = config.clone();
        if let Some(id) = v["data"][0]["id"].as_str() {
            config["model_id"] = json!(id);
        }
        Ok(config)
    }
    async fn encode(&self, text: &str) -> Result<Vec<u32>> {
        let mut v = self
            .json("/tokenize", &json!({"content":text,"parse_special":true}))
            .await?;
        Ok(serde_json::from_value(v["tokens"].take())?)
    }

    pub async fn tokens(&self, req: &Value) -> Result<Vec<u32>> {
        self.tokens_cached(req, None).await
    }

    pub async fn tokens_cached(
        &self,
        req: &Value,
        prefix: Option<&mut Prefix>,
    ) -> Result<Vec<u32>> {
        if matches!(self, Self::Replay(_)) {
            return Ok(req.to_string().bytes().map(u32::from).collect());
        }
        let rendered = self.json("/apply-template", req).await?;
        let text = rendered["prompt"].as_str().context("missing prompt")?;
        if rendered["image_tokens"].is_null()
            && let Some(cache) = prefix
        {
            return cache.tokenize(self, text).await;
        }
        let mut ids = self.encode(text).await?;
        // /apply-template reports the aggregate grid size. With one
        // unambiguous pad we can also place its cells at the true offset.
        let extra = rendered["image_tokens"].as_u64().unwrap_or_default() as usize;
        ensure!(extra <= 262144, "image budget");
        if extra > 0 {
            let images = req["messages"]
                .as_array()
                .context("missing messages")?
                .iter()
                .flat_map(|m| m["content"].as_array().into_iter().flatten())
                .filter(|part| part["type"] == "image_url")
                .count();
            ensure!(images > 0 && extra >= images, "invalid image count");
            if images == 1 && extra > 1 {
                let pad = self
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
    pub async fn complete(&mut self, req: &Value) -> Result<Reply> {
        self.complete_turn(req, false, None).await
    }
    pub async fn complete_turn(
        &mut self,
        req: &Value,
        recover: bool,
        admission: Option<tokio::sync::watch::Sender<bool>>,
    ) -> Result<Reply> {
        if let Self::Replay(script) = self {
            return script.complete(req, recover).await;
        }
        let mut decoder = Decoder::default();
        let sse = req["stream"] == true;
        let start = Instant::now();
        let mut body = self.request("/v1/chat/completions", req).await?;
        if let Some(admit) = admission {
            admit.send_replace(true);
        }
        while let Some(frame) = body.frame().await {
            if let Ok(bytes) = frame?.into_data() {
                let offset = decoder.text().len();
                decoder.push(&bytes, sse, start.elapsed().as_millis() as u64)?;
                if !recover && decoder.text().len() > offset && req["metadata"]["closing"] != true {
                    events::emit(
                        &req["metadata"],
                        if req.get("h20_side").is_some() {
                            "side_text"
                        } else {
                            "text"
                        },
                        || json!(&decoder.text()[offset..]),
                    )
                    .await;
                }
            }
        }
        // A live correction can arrive after streaming has begun. Account
        // for the discarded generation before replanning on the new input.
        let superseded =
            req.get("h20_side").is_none() && req["metadata"]["closing"] != true && live::stale();
        let r = decoder.finish_turn(sse, recover, superseded)?;
        if (!sse || recover) && !r.text.is_empty() && req["metadata"]["closing"] != true {
            events::emit(
                &req["metadata"],
                if req.get("h20_side").is_some() {
                    "side_text"
                } else {
                    "text"
                },
                || json!(r.text),
            )
            .await;
        }
        Ok(r)
    }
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
#[tokio::test]
async fn separated() {
    let rig = |s| {
        Backend::Replay([json!({"choices":[{"message":{"content":s},"finish_reason":"stop"}],"usage":{"completion_tokens":1}})].into())
    };
    let (mut a, mut b) = (rig("a"), rig("b"));
    let (a, b) = tokio::join!(a.complete(&Value::Null), b.complete(&Value::Null));
    assert_eq!((a.unwrap().text, b.unwrap().text), ("a".into(), "b".into()));
    for code in [400, 429, 503] {
        let router = axum::Router::new()
            .fallback(move || async move { axum::http::StatusCode::from_u16(code).unwrap() });
        assert!(
            Backend::Native(router)
                .complete(&Value::Null)
                .await
                .is_err()
        );
    }
}
impl Backend {
    pub fn is_native(&self) -> bool {
        match self {
            #[cfg(any(test, feature = "native"))]
            Self::Native(_) => true,
            _ => false,
        }
    }
    pub async fn warm(&self, req: &Value) -> Result<()> {
        ensure!(self.is_native(), "not a local worker");
        let result = self.json("/v1/chat/completions", req).await?;
        ensure!(
            result["usage"]["completion_tokens"]
                .as_u64()
                .is_some_and(|n| n <= 1),
            "warm-up failed"
        );
        Ok(())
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
    let err = Backend::Native(router)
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
