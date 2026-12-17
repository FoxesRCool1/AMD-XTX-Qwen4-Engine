use super::*;

pub(super) async fn tokenize(
    State(app): State<Arc<App>>,
    Extension(slot): Extension<Admission>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    tokio::task::spawn_blocking(move || {
        let _slot = slot;
        tokenize_body(&app, parse(&body)?)
    })
    .await
    .map_err(|e| ApiError::from(Failure::Internal(e.to_string())))?
}

fn tokenize_body(app: &App, mut req: Value) -> Result<Json<Value>, ApiError> {
    let ids = if req.get("messages").is_some() {
        if req.get("content").is_some() || req.get("segments").is_some() {
            return Err(ApiError::bad("send messages or rendered content, not both"));
        }
        // Same renderer and image expansion as chat. A count never commits spans.
        prepare::tokenize_request(app, &req, false)?.ids
    } else {
        let Value::String(text) = req["content"].take() else {
            return Err(ApiError::bad("\"content\" must be a string"));
        };
        if let Some(cuts) = req.get_mut("segments") {
            let ends = serde_json::from_value(cuts.take())
                .map_err(|_| ApiError::bad("expected [end_byte, allow_special] segments"))?;
            let prompt = template::native::Prompt::from_parts(text, ends).map_err(ApiError::bad)?;
            prepare::Prompt::Native(prompt).encode(&app.tok, None).0
        } else {
            let special = req.get("parse_special").and_then(Value::as_bool) != Some(false);
            app.tok.encode(&text, special)
        }
    };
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

pub(super) async fn detokenize(
    State(app): State<Arc<App>>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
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

pub(super) async fn apply_template(
    State(app): State<Arc<App>>,
    Extension(slot): Extension<Admission>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    tokio::task::spawn_blocking(move || {
        let _slot = slot;
        render_prompt(&app, &parse(&body)?).map(Json)
    })
    .await
    .map_err(|e| ApiError::from(Failure::Internal(e.to_string())))?
}
