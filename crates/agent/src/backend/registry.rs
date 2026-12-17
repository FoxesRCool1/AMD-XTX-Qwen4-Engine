//! Declarative protocols. The model name alone never selects a tokenizer.
//! Clones used for Side and Swarm share one binding and its invalidation.
use super::*;
use std::sync::{
    Arc, RwLock,
    atomic::{AtomicBool, Ordering},
};

pub(super) const PRIMARY: &str = "9ac1d6d207656af457571f7acd06896f0af1a71c40cd14ea1c99d2c1d2bd1832";
const LAYOUT: &str = "Qwen4-35B-A3B UD-IQ4_XS";
const ENGINE: &str = "amd-engine-chat-v1";
const MESSAGES: &str = "messages-v1";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Format {
    Engine,
    Messages,
    #[cfg(test)]
    Bytes,
    #[cfg(test)]
    Scalars,
    #[cfg(test)]
    Utf16,
}

// The only executable implementations are compiled into this binary.
// Fixture formats have no CLI option and cannot be selected by an HTTP peer.
struct Registration {
    format: Format,
    id: &'static str,
    option: Option<&'static str>,
    primary: Option<&'static str>,
}

const PROFILES: &[Registration] = &[
    Registration {
        format: Format::Engine,
        id: ENGINE,
        option: Some("engine"),
        primary: Some(PRIMARY),
    },
    Registration {
        format: Format::Messages,
        id: MESSAGES,
        option: Some("messages"),
        primary: None,
    },
    #[cfg(test)]
    Registration {
        format: Format::Bytes,
        id: "fixture-bytes-v1",
        option: None,
        primary: None,
    },
    #[cfg(test)]
    Registration {
        format: Format::Scalars,
        id: "fixture-scalars-v1",
        option: None,
        primary: None,
    },
    #[cfg(test)]
    Registration {
        format: Format::Utf16,
        id: "fixture-utf16-v1",
        option: None,
        primary: None,
    },
];

pub(crate) fn profiles() -> Value {
    let profiles = PROFILES
        .iter()
        .filter_map(|p| {
            p.option.map(|name| {
                json!({"name":name,"adapter":p.id,"primary_sha256":p.primary,
            "text_only":p.format == Format::Messages})
            })
        })
        .collect::<Vec<_>>();
    json!({"schema":1,"transport":"127.0.0.1","default_port":8090,"profiles":profiles})
}

impl Format {
    pub fn id(self) -> &'static str {
        PROFILES
            .iter()
            .find(|p| p.format == self)
            .expect("registered adapter")
            .id
    }
    #[cfg(test)]
    pub fn fixture(name: &str) -> Self {
        PROFILES
            .iter()
            .find(|p| p.option.is_none() && p.id == name)
            .expect("fixture adapter")
            .format
    }
}

impl std::str::FromStr for Format {
    type Err = anyhow::Error;
    fn from_str(name: &str) -> Result<Self> {
        PROFILES
            .iter()
            .find(|p| p.option == Some(name))
            .map(|p| p.format)
            .context("unknown adapter, choose engine or messages")
    }
}

pub(super) struct Profile {
    pub format: Format,
    pub model: String,
    pub fingerprint: String,
    identity: String,
    pub caps: capabilities::Capabilities,
    pub stale: AtomicBool,
    pub performance: performance::History,
    pub discrepancy: std::sync::atomic::AtomicU64,
}

#[derive(Clone, Default)]
pub struct Registry {
    pub(super) render: Render,
    pub(super) expected: Option<String>,
    pub(super) explicit: Option<Format>,
    bound: Arc<RwLock<Option<Arc<Profile>>>>,
    pub(super) no_tools: bool,
    pub(super) refresh: Arc<tokio::sync::Mutex<()>>,
    revoked: Arc<AtomicBool>,
    probe: Arc<tokio::sync::OnceCell<String>>,
}

pub(super) fn invalid(reason: &str) -> anyhow::Error {
    Failure::InvalidTemplate.diagnostic(reason)
}

fn select(model: &Value, explicit: Option<Format>) -> Result<Format> {
    let meta = &model["meta"];
    let config = &meta["engine"];
    let digest = &config["ngram"]["primary_sha256"];
    let exact = digest
        .as_str()
        .and_then(|sha| PROFILES.iter().find(|p| p.primary == Some(sha)))
        .map(|p| p.format);
    let layout = config["profile"] == LAYOUT;
    let protocol = &meta["chat_protocol"];
    let engine = layout && model["owned_by"] == "amd-engine" || *protocol == ENGINE;
    if (exact.is_some() || engine)
        && (!protocol.is_null() && *protocol != ENGINE || !config["profile"].is_null() && !layout)
    {
        return Err(invalid(
            "model identity conflicts with the engine layout or chat format",
        ));
    }
    let choice = explicit.or(exact).or_else(|| {
        if engine {
            Some(Format::Engine)
        } else if *protocol == MESSAGES {
            Some(Format::Messages)
        } else {
            None
        }
    });
    match choice {
        Some(Format::Engine) if engine || exact.is_some() => Ok(Format::Engine),
        Some(Format::Messages)
            if !engine && exact.is_none() && (protocol.is_null() || *protocol == MESSAGES) =>
        {
            Ok(Format::Messages)
        }
        Some(_) => Err(invalid(
            "requested adapter conflicts with model identity or chat format",
        )),
        None => Err(invalid(
            "unknown chat format. Use --adapter messages only for a compatible local chat server with /apply-template and /tokenize",
        )),
    }
}

impl Registry {
    pub(super) fn profile(&self) -> Result<Arc<Profile>> {
        ensure!(
            !self.revoked.load(Ordering::Acquire),
            invalid("model identity changed. Reconnect before using this session")
        );
        self.bound
            .read()
            .unwrap()
            .clone()
            .ok_or_else(|| invalid("inspect the chat format before sending messages"))
    }

    #[cfg(test)]
    pub(super) fn fixed(format: Format) -> Self {
        Self::recording(format, &json!({"seq_ctx":4096,"seqs":1}))
    }

    pub(super) fn recording(format: Format, config: &Value) -> Self {
        let binding = Profile {
            format,
            model: "amd-engine".into(),
            fingerprint: hash(serde_json::to_vec(&(format.id(), config)).unwrap()),
            identity: format.id().into(),
            stale: AtomicBool::new(false),
            performance: Default::default(),
            discrepancy: Default::default(),
            caps: capabilities::Capabilities::new(format, config, &Value::Null, false, true)
                .unwrap(),
        };
        Self {
            bound: Arc::new(RwLock::new(Some(Arc::new(binding)))),
            ..Self::default()
        }
    }

    pub(super) fn revoke(&self) {
        let mut bound = self.bound.write().unwrap();
        self.revoked.store(true, Ordering::Release);
        if let Some(old) = bound.take() {
            old.stale.store(true, Ordering::Release);
        }
    }

    pub(super) async fn inspect(&self, transport: &Transport, model: Value) -> Result<Value> {
        let result = self.bind(transport, model).await;
        if result.is_err() {
            self.revoke();
        }
        result
    }

    async fn bind(&self, transport: &Transport, model: Value) -> Result<Value> {
        let format = select(&model, self.explicit)?;
        self.render.check(format)?;
        let meta = &model["meta"];
        let engine = &meta["engine"];
        let generic = format == Format::Messages;
        let id = model["id"].as_str().filter(|s| !s.trim().is_empty());
        let mut config = if generic {
            let ctx = meta.get("n_ctx").unwrap_or(&engine["seq_ctx"]);
            let sequence = ctx
                .as_u64()
                .map(|n| n.min(engine["seq_ctx"].as_u64().unwrap_or(n)));
            json!({"seq_ctx":sequence,"seqs":1,"text_only":true,"ctx":engine["ctx"],"identity":meta.get("identity").unwrap_or(&engine["identity"])})
        } else {
            engine.clone()
        };
        // Layout and wire compatibility cannot vouch for a different
        // checkpoint's tool grammar, projector or native optimizations.
        let digest = &engine["ngram"]["primary_sha256"];
        if !generic && !digest.is_null() && digest != PRIMARY {
            config["text_only"] = json!(true);
            for name in [
                "mmproj",
                "native_checkpoint",
                "h20_side",
                "isolated_swarm",
                "mtp_active",
            ] {
                config[name] = json!(false);
            }
        }
        ensure!(
            config["seq_ctx"].as_u64().is_some_and(|n| n > 0),
            Failure::InvalidOutput.diagnostic("missing seq_ctx")
        );
        let target = if generic {
            id.ok_or_else(|| invalid("messages adapter requires a model id"))?
        } else {
            // An engine may publish a display ID and a distinct chat alias.
            engine["chat_model"].as_str().or(id).unwrap_or("amd-engine")
        };
        let backend = if matches!(transport, Transport::Http(_)) {
            "loopback"
        } else {
            "native"
        };
        // Some compatible servers report the time of the listing as "created".
        // A public probe identifies the observed rendering, never the weights.
        let probe = if generic {
            Some(
                self.probe
                    .get_or_try_init(|| probe::verify_messages(transport, target))
                    .await?,
            )
        } else {
            None
        };
        let port = match transport {
            Transport::Http(port) => Some(*port),
            _ => None,
        };
        let identity = json!({
            "port":port,"capabilities":meta["capabilities"],"engine_caps":engine["capabilities"],
            "instance":meta["instance_id"],"reload":meta["reload_id"],"driver":meta["driver"],
            "generic_epoch":generic.then_some(&engine["worker_epoch"]),
            "engine_driver":engine["driver"],"slots":meta["slots"],"engine_slots":engine["seqs"],
            "text_only":engine["text_only"],"engine_reload":engine["reload_id"],"total":config["ctx"],"mtp_active":config["mtp_active"],
            "protocol_probe":probe,"owner":model["owned_by"],"ftype":meta["ftype"],
            "vocab":meta["n_vocab"],"parameters":meta["n_params"],"size":meta["size"],
            "model":id,"target":target,"layout":engine["profile"],
            "weights":engine["ngram"]["primary_sha256"],"table":engine["ngram"]["payload_sha256"],
            "template":engine["ngram"]["template_sha256"],"identity":meta["identity"],"engine_identity":engine["identity"],
            "adapter":format.id(),"backend":backend,"revision":engine["binary_mtime"],
            "started":(!generic).then_some(&model["created"]),"ctx":config["seq_ctx"],"kv":config["kv"],
            "seqs":config["seqs"],"sampling":config["sampling"],"vision":config["mmproj"],
            "images":config["image_tokens"],"thinking":config["reasoning_budget"],
            "no_tools_note":config["no_tools_note"],"mtp":config["mtp_block"]
        });
        let operations = [
            &config["h20_side"],
            &config["native_checkpoint"],
            &config["isolated_swarm"],
        ];
        let identity = hash(serde_json::to_vec(&(identity, operations))?);
        // The engine retains the same immutable mappings across /sleep.
        // Retire handles and probe results on unload, keeping the chat usable.
        let fingerprint = hash(serde_json::to_vec(&(&identity, &engine["worker_epoch"]))?);
        ensure!(
            self.expected.as_ref().is_none_or(|f| f == &fingerprint),
            invalid("saved model identity changed. Inspect and run model-switch again")
        );
        let mut bound = self.bound.write().unwrap();
        ensure!(
            !self.revoked.load(Ordering::Acquire)
                && bound.as_ref().is_none_or(|p| p.identity == identity),
            invalid("model or rendering identity changed. Reconnect before using this session")
        );
        if bound.as_ref().is_none_or(|p| p.fingerprint != fingerprint) {
            let caps =
                capabilities::Capabilities::new(format, &config, meta, port.is_none(), false)?;
            if let Some(old) = bound.replace(Arc::new(Profile {
                format,
                model: target.into(),
                identity,
                fingerprint: fingerprint.clone(),
                caps,
                stale: AtomicBool::new(false),
                performance: Default::default(),
                discrepancy: Default::default(),
            })) {
                old.stale.store(true, Ordering::Release);
            }
        }
        let profile = bound.as_ref().unwrap();
        config["seq_ctx"] = json!(profile.caps.sequence_limit());
        let declarations = meta.get("capabilities").unwrap_or(&engine["capabilities"]);
        config["limits"] = json!({});
        for key in [
            "max_input_tokens",
            "max_output_tokens",
            "internal_positions",
            "uncertainty_tokens",
        ] {
            if let Some(n) = declarations.get(key) {
                config["limits"][key] = n.clone();
            }
        }
        if format == Format::Engine && declarations.get("internal_positions").is_none() {
            config["limits"]["legacy_margin"] = json!(true);
        }
        if profile.caps.estimated() {
            config["estimated"] = json!(true);
        }
        if config["mmproj"] == true && profile.caps.require("images").is_err() {
            config["mmproj"] = json!(false);
        }
        config["streaming"] = json!(profile.caps.require("streaming").is_ok());
        config["h20_side"] = json!(profile.caps.require("fork").is_ok());
        config["isolated_swarm"] = json!(profile.caps.require("batching").is_ok());
        config["native_checkpoint"] = json!(profile.caps.require("checkpoint").is_ok());
        if self.no_tools || !profile.caps.tools() {
            config["text_only"] = json!(true);
        }
        // The wire alias may itself be an authenticated URL. Events and
        // switch previews only need a short display label.
        config["model_id"] = json!(id.filter(|name| {
            name.len() <= 128
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))
        }));
        config["chat_model"] = json!(target);
        config["adapter"] = json!(format.id());
        config["fingerprint"] = json!(fingerprint);
        config["performance_id"] = json!(performance::key(&config, meta)?);
        Ok(config)
    }
}
