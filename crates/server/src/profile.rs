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
) -> Result<(Arc<Weights>, Options, MtpRevision), String> {
    let replacement = model::ngram::resolve(ngram.map(Into::into)).map_err(|e| e.to_string())?;
    let path = model::resolve_model(explicit.map(Into::into))?;
    let w = Weights::open_with_ngram(&path, replacement.as_deref()).map_err(|e| e.to_string())?;
    let options = match w.layout {
        Layout::Qwen4UdIq4Xs => Options::serving(),
    };
    let mtp = model::verify::mtp_revision(&w.model, w.cfg.n_layer);
    eprintln!(
        "amd-engine-server: {} from {} (MTP {})",
        w.layout.name(),
        path.display(),
        mtp.name()
    );
    if mtp != MtpRevision::Update20261207 {
        eprintln!("amd-engine-server: the measured speeds need the MTP update of 2026-12-07");
    }
    eprintln!("amd-engine-server: n-gram {}", w.ngram);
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
        eprintln!("amd-engine-server: hashing primary weights and selected host table");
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

fn hex(hash: Sha256) -> String {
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
