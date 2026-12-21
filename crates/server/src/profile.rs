//! Select defaults only after the loader has checked both shards. Both known MTP
//! revisions use the same measured serving settings.
use crate::{api::App, engine_worker::Options};
use model::{
    Weights,
    verify::{Layout, MtpRevision},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub fn select(
    explicit: Option<String>,
    ngram: Option<String>,
    active: bool,
) -> Result<(Arc<Weights>, Options, MtpRevision), String> {
    let replacement = model::ngram::resolve(ngram.map(Into::into)).map_err(|e| e.to_string())?;
    let source = model::model_source(explicit.is_some());
    let path = model::resolve_model(explicit.map(Into::into))?;
    let w = Weights::open_with_ngram(&path, replacement.as_deref()).map_err(|e| e.to_string())?;
    let options = match w.layout {
        Layout::Qwen4UdIq4Xs => Options::serving(),
    };
    let mtp = if active {
        model::verify::mtp_revision(&w.model, w.cfg.n_layer)
    } else {
        MtpRevision::Unknown
    };
    eprintln!(
        "crimson-server: {} from {} via {source} (MTP {})",
        w.layout.name(),
        path.display(),
        if active { mtp.name() } else { "disabled" }
    );
    if active && mtp != MtpRevision::Update20261207 {
        eprintln!("crimson-server: the measured speeds need the MTP update of 2026-12-07");
    }
    eprintln!("crimson-server: n-gram {}", w.ngram);
    Ok((Arc::new(w), options, mtp))
}

/// Path-free metadata for --print-config and /v1/models. Hash only on request,
/// from the actual mappings, outside request processing.
pub fn ngram(w: &Weights, hash: bool) -> Value {
    let t = w.ngram;
    let mut value = json!({
        "source": t.source(), "format": t.format.name(), "row_bytes": t.row_bytes,
        "bytes": t.bytes, "offset": t.offset, "mapped_bytes": t.mapped_bytes,
    });
    if hash {
        eprintln!("crimson-server: hashing primary weights and selected host table");
        let table = &w.model.files[w.ple_table.t.shard].mmap;
        value["primary_sha256"] = json!(sha256(&w.model.files[0].mmap));
        if let Ok(template) = w.model.kv_str("tokenizer.chat_template") {
            value["template_sha256"] = json!(sha256(template.as_bytes()));
        }
        let (file, payload) = table_hashes(table, t.offset as usize, t.bytes as usize);
        value["file_sha256"] = json!(file);
        value["payload_sha256"] = json!(payload);
    }
    value
}

pub(crate) fn hex(hash: Sha256) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(&mut out, "{byte:02x}").unwrap();
    }
    out
}

fn sha256(bytes: &[u8]) -> String {
    hex(Sha256::new().chain_update(bytes))
}

// Hash both forms during one pass over the table, which may exceed available RAM.
fn table_hashes(file: &[u8], offset: usize, len: usize) -> (String, String) {
    let (header, data) = file.split_at(offset);
    let (data, trailer) = data.split_at(len);
    let mut whole = Sha256::new().chain_update(header);
    let mut payload = Sha256::new();
    for chunk in data.chunks(256 * 1024) {
        whole.update(chunk);
        payload.update(chunk);
    }
    (hex(whole.chain_update(trailer)), hex(payload))
}

#[test]
fn payload_excludes_header_and_padding() {
    let (file, payload) = table_hashes(b"headerabc\0\0", 6, 3);
    assert_eq!(file, sha256(b"headerabc\0\0"));
    assert_eq!(
        payload,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

pub fn sampling(app: &App) -> Value {
    // Keep the shortest round-trippable f32 (e.g. 0.95) when JSON widens it to f64.
    let decimal = |v: f32| v.to_string().parse::<f64>().unwrap();
    let settings = |thinking, forced| {
        let s = app.sampling_defaults(thinking, forced);
        json!({
            "temperature": decimal(s.temp), "top_p": decimal(s.top_p), "top_k": s.top_k,
            "presence_penalty": decimal(s.present)
        })
    };
    json!({
        "thinking": settings(true, false),
        "plain": settings(false, false),
        "plain_forced_call": settings(false, true),
    })
}

/// Enable only on an explicit loopback listener. The default does not parse advice.
pub(super) fn swarm(config: &mut serde_json::Value, addr: &str) -> Result<(), String> {
    let Some(mode) = std::env::var_os("AMD_SWARM") else {
        return Ok(());
    };
    if !matches!(mode.to_str(), Some("shadow" | "on"))
        || !addr
            .parse::<std::net::SocketAddr>()
            .is_ok_and(|a| a.ip().is_loopback())
    {
        return Err("AMD_SWARM expects shadow or on and a loopback address".into());
    }
    config["swarm"] = serde_json::json!(mode.to_str());
    Ok(())
}

pub(super) fn controller(app: &mut App, _model: &model::gguf::Model) -> Result<(), String> {
    let mode = std::env::var("AMD_DECISION").unwrap_or_default();
    if matches!(mode.as_str(), "" | "disabled") {
        return Ok(());
    }
    if !matches!(mode.as_str(), "auto" | "shadow" | "advise" | "enforce") {
        return Err("AMD_DECISION expects disabled, auto, shadow, advise or enforce".into());
    }
    #[cfg(feature = "decision")]
    app.init_controller(_model);
    if app.config["decision_mode"].is_null() {
        if mode == "enforce" {
            return Err("AMD_DECISION=enforce requires a decision build, --hash-weights and a validated AMD_DECISION_BUNDLE".into());
        }
        app.config["decision_fallback"] = json!(if cfg!(feature = "decision") {
            "bundle_unavailable"
        } else {
            "feature_disabled"
        });
        eprintln!(
            "decision: using deterministic server defaults ({})",
            app.config["decision_fallback"]
        );
    }
    Ok(())
}

/// Compute once from the mapping used to construct the worker. Length prefixes
/// preserve token boundaries. No weights are scanned without --hash-weights.
pub fn identity(w: &Weights, app: &App, projector: Option<&str>, hash: bool) -> Value {
    let m = &w.model;
    let mut vocab = Sha256::new();
    for key in [
        "tokenizer.ggml.tokens",
        "tokenizer.ggml.merges",
        "tokenizer.ggml.token_type",
    ] {
        let entries = m
            .kv(key)
            .and_then(|v| v.as_array())
            .expect("validated tokenizer");
        vocab.update((entries.len() as u64).to_le_bytes());
        for v in entries {
            if let Some(text) = v.as_str() {
                vocab.update((text.len() as u64).to_le_bytes());
                vocab.update(text.as_bytes());
            } else {
                vocab.update(v.as_i64().unwrap_or(1).to_le_bytes());
            }
        }
    }
    let sections = m
        .kv("qwen4exp.rope.dimension_sections")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().map(|v| v.as_u64()).collect::<Vec<_>>());
    let vision = projector.map(|path| {
        let digest = hash
            .then(|| {
                model::gguf::Model::open(path)
                    .ok()
                    .map(|p| sha256(&p.files[0].mmap))
            })
            .flatten();
        json!({"active":true,"sha256":digest})
    });
    json!({
        "backend":env!("ENGINE_VERSION"), "architecture":"qwen4exp",
        "quantization":"UD-IQ4_XS","adapter_weights":[], "projector":vision,
        "tokenizer":{"pre":"qwen4","sha256":hex(vocab)},
        "special":{"eos":app.tok.eos,"pad":app.tok.pad,"ids":app.tok.special_ids(),
            "add_bos":false,"add_eos":false},
        "positions":{"sections":sections,"base":m.kv_f64("qwen4exp.rope.freq_base").ok(),
            "dimensions":m.kv_u64("qwen4exp.rope.dimension_count").ok(),
            "trained":m.kv_u64("qwen4exp.context_length").ok()},
        "template":{"renderer":"engine-chat-v1",
            "sha256":m.kv_str("tokenizer.chat_template").ok().map(|t|sha256(t.as_bytes()))}
    })
}
