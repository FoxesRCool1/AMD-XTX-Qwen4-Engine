//! Evidence belongs to one binding. The worker can narrow a registered contract,
//! never choose a tool policy or turn a declaration into a successful test.
use super::*;
use std::collections::BTreeMap;
use std::sync::RwLock;

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum State {
    Unknown,
    Unsupported,
    Declared,
    Verified,
    Blocked,
}
use State::*;

#[derive(Clone, Copy, Serialize)]
struct Fact {
    state: State,
    source: &'static str,
    reason: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<u64>,
}

const fn fact(state: State, source: &'static str, reason: &'static str) -> Fact {
    Fact {
        state,
        source,
        reason,
        limit: None,
    }
}
const UNKNOWN: Fact = fact(Unknown, "none", "no evidence for this binding");
const PROTOCOL: Fact = fact(Declared, "chat protocol", "registered wire contract");
const ABSENT: Fact = fact(Unsupported, "adapter", "not represented by this adapter");
const DISABLED: Fact = fact(Unsupported, "worker", "disabled by backend");
const LOCAL: Fact = fact(Verified, "harness", "implemented locally");
const PROBED: Fact = fact(
    Verified,
    "template probe",
    "distinct system role and nonempty token IDs",
);

impl Fact {
    fn limit(self, n: u64) -> Self {
        Self {
            limit: Some(n),
            ..self
        }
    }
    fn available(self) -> bool {
        matches!(self.state, Declared | Verified)
    }
}

#[derive(Clone, Copy, Serialize)]
struct Decision {
    format: Fact,
    backend: Fact,
    session: Fact,
    enabled: bool,
    reason: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    limit: Option<u64>,
}

fn decide(format: Fact, backend: Fact, session: Fact, needs_probe: bool) -> Decision {
    let facts = [format, backend, session];
    let limit = facts.iter().filter_map(|f| f.limit).min();
    let denial = facts
        .iter()
        .find(|f| !f.available())
        .map(|f| f.reason)
        .or_else(|| {
            (needs_probe && backend.state != Verified).then_some("requires successful JSON probe")
        });
    Decision {
        format,
        backend,
        session,
        enabled: denial.is_none(),
        reason: denial.unwrap_or("session permits this contract"),
        limit,
    }
}

pub(super) struct Capabilities {
    rows: BTreeMap<&'static str, Decision>,
    json: RwLock<Fact>,
    pub probe: tokio::sync::Mutex<()>,
}

impl Capabilities {
    pub fn new(
        format: Format,
        config: &Value,
        meta: &Value,
        native: bool,
        replay: bool,
    ) -> Result<Self> {
        let engine = format == Format::Engine;
        let messages = format == Format::Messages;
        let fixture = !engine && !messages;
        let engine_caps = &meta["engine"]["capabilities"];
        let declarations = meta.get("capabilities").unwrap_or(engine_caps);
        ensure!(
            engine_caps.is_null() || engine_caps == declarations,
            Failure::InvalidOutput.diagnostic("conflicting capability declarations")
        );
        ensure!(
            declarations.is_null() || declarations["schema"] == 1,
            Failure::InvalidOutput.diagnostic("unknown capabilities schema")
        );
        let declared = |name: &str, fallback: Fact| -> Result<Fact> {
            Ok(match declarations.get(name) {
                None => fallback,
                Some(Value::Bool(false)) => DISABLED,
                Some(Value::Bool(true)) => fact(Declared, "capabilities v1", "worker declaration"),
                _ => return Err(Failure::InvalidOutput.diagnostic("invalid capability flag")),
            })
        };
        let number = |v: &Value| {
            v.as_u64().filter(|n| *n > 0).map_or(UNKNOWN, |n| {
                fact(Declared, "worker", "reported capacity").limit(n)
            })
        };
        let optional = |v: &Value| match v.as_bool() {
            Some(true) => PROTOCOL,
            Some(false) => DISABLED,
            None => UNKNOWN,
        };
        let tool_format = if messages { ABSENT } else { PROTOCOL };
        let digest = &config["ngram"]["primary_sha256"];
        let unknown_weights = engine && !digest.is_null() && digest != registry::PRIMARY;
        let tools = if unknown_weights {
            fact(Unsupported, "registry", "unregistered weights, text only")
        } else if engine && config["text_only"] == true {
            DISABLED
        } else {
            declared("tools", tool_format)?
        };
        let mut rows = BTreeMap::new();
        let mut add = |name, model, backend| {
            rows.insert(name, decide(model, backend, LOCAL, false));
        };
        add("roles", PROTOCOL, PROTOCOL);
        add(
            "native_qwen4",
            if engine { PROTOCOL } else { ABSENT },
            declared("native_qwen4", UNKNOWN)?,
        );
        add(
            "system",
            PROTOCOL,
            if !declared("system", PROTOCOL)?.available() {
                DISABLED
            } else if messages && !replay {
                PROBED
            } else {
                PROTOCOL
            },
        );
        let results = if tools.available() {
            declared("tool_results", tools)?
        } else {
            tools
        };
        let tools = if tools.available() && !results.available() {
            fact(Unsupported, "worker", "requires a tool result channel")
        } else {
            tools
        };
        add("tools", tool_format, tools);
        add("tool_results", tool_format, results);
        add(
            "parallel_calls",
            tool_format,
            if tools.available() {
                declared("parallel_calls", tool_format)?
            } else {
                tools
            },
        );
        add(
            "images",
            tool_format,
            if fixture || replay || config["mmproj"] == true {
                declared("images", PROTOCOL)?
            } else {
                DISABLED
            },
        );
        add(
            "image_tokens",
            tool_format,
            number(&config["image_tokens"][1]),
        );
        add(
            "document_preview_bytes",
            PROTOCOL,
            LOCAL.limit(media::DOCUMENT_PREVIEW as u64),
        );
        add(
            "attachment_bytes",
            PROTOCOL,
            LOCAL.limit(media::ATTACHMENT_BYTES as u64),
        );
        let streaming = declared("streaming", PROTOCOL)?;
        add("streaming", PROTOCOL, streaming);
        add(
            "reasoning_channel",
            if engine { PROTOCOL } else { UNKNOWN },
            if engine { PROTOCOL } else { UNKNOWN },
        );
        add("json_schema", ABSENT, UNKNOWN);
        add("stop", PROTOCOL, PROTOCOL);
        add("errors", LOCAL, PROTOCOL);
        let estimated = replay && !fixture || declared("estimated_count", DISABLED)?.available();
        let input = number(&declarations["max_input_tokens"]);
        ensure!(
            declarations.get("max_input_tokens").is_none() || input.available(),
            Failure::InvalidOutput.diagnostic("invalid input limit")
        );
        for k in ["internal_positions", "uncertainty_tokens"] {
            ensure!(
                declarations.get(k).is_none_or(Value::is_u64),
                Failure::InvalidOutput.diagnostic("invalid context reserve")
            );
        }
        let positions = number(&config["identity"]["positions"]["trained"]);
        let total = number(&config["ctx"]);
        let context = number(&config["seq_ctx"]);
        let context = context.limit(
            context
                .limit
                .context("missing sequence limit")?
                .min(total.limit.unwrap_or(u64::MAX)),
        );
        let effective = context
            .limit
            .unwrap()
            .min(positions.limit.unwrap_or(u64::MAX));
        add("context", LOCAL, total);
        add(
            "sequence",
            if positions.available() {
                positions
            } else {
                PROTOCOL
            },
            context,
        );
        add("positions", positions, context);
        add(
            "input",
            LOCAL.limit(effective),
            if input.available() { input } else { context },
        );
        let output = number(&declarations["max_output_tokens"]);
        ensure!(
            declarations.get("max_output_tokens").is_none() || output.available(),
            Failure::InvalidOutput.diagnostic("invalid output limit")
        );
        let output = if output.available() { output } else { context };
        add(
            "output",
            LOCAL.limit(budget::MAX_OUTPUT.min(effective)),
            output,
        );
        add(
            "exact_count",
            PROTOCOL,
            if estimated { DISABLED } else { PROTOCOL },
        );
        add(
            "estimated_count",
            LOCAL,
            if estimated { LOCAL } else { DISABLED },
        );
        add("cancel_ack", LOCAL, if replay { LOCAL } else { UNKNOWN });
        add("safe_resume", LOCAL, UNKNOWN);
        add("slots", LOCAL, number(&config["seqs"]));
        add(
            "prefill_chunk",
            LOCAL,
            number(&config["prefill_chunk_tokens"]),
        );
        add("speculation", LOCAL, optional(&config["mtp_active"]));
        add(
            "prefix_reuse",
            PROTOCOL,
            if engine && config["ngram"]["primary_sha256"] == registry::PRIMARY {
                fact(Verified, "primary digest", "audited special-token boundary")
            } else {
                UNKNOWN
            },
        );
        add("physical_sharing", LOCAL, UNKNOWN);
        let local = native && engine && !unknown_weights;
        let checkpoint = if local && config["seqs"] == 1 && config["native_checkpoint"] == true {
            PROTOCOL
        } else {
            ABSENT
        };
        add("checkpoint", LOCAL, checkpoint);
        add("restore", LOCAL, checkpoint);
        add(
            "fork",
            LOCAL,
            if engine
                && !replay
                && streaming.available()
                && config["h20_side"] == true
                && config["seqs"] == 1
            {
                declared("fork", PROTOCOL)?
            } else {
                ABSENT
            },
        );
        #[cfg(feature = "probe4")]
        private::scores(config, local && !replay && !estimated, declared, &mut add)?;
        // Only our private worker owns both seats and their scheduler.
        let pair = local && config["seqs"] == 2 && config["isolated_swarm"] == true;
        add(
            "batching",
            LOCAL,
            if pair {
                declared("batching", PROTOCOL)?
            } else {
                UNKNOWN
            },
        );
        add(
            "draft_prefill",
            LOCAL,
            if local && config["seqs"] == 1 && !estimated {
                declared("draft_prefill", PROTOCOL)?
            } else {
                UNKNOWN
            },
        );
        add(
            "cache_codec",
            LOCAL,
            if config["kv"].is_string() {
                PROTOCOL
            } else {
                UNKNOWN
            },
        );
        add(
            "resource_report",
            LOCAL,
            if config["prefill_scratch_bytes"].is_u64() {
                PROTOCOL
            } else {
                UNKNOWN
            },
        );
        Ok(Self {
            rows,
            json: RwLock::new(declared("json_object", UNKNOWN)?),
            probe: Default::default(),
        })
    }

    pub fn sequence_limit(&self) -> u64 {
        self.rows["sequence"].limit.unwrap()
    }
    pub fn estimated(&self) -> bool {
        self.rows["estimated_count"].enabled
    }
    pub fn tools(&self) -> bool {
        self.rows["tools"].enabled
    }
    pub fn native_qwen4(&self) -> bool {
        self.rows["native_qwen4"].enabled
    }
    pub fn require(&self, name: &str) -> Result<()> {
        let row = self.rows[name];
        ensure!(
            row.enabled,
            Failure::MissingCapability.diagnostic(format!("{name}: {}", row.reason))
        );
        Ok(())
    }
}

mod report;

mod output;

#[cfg(feature = "probe4")]
mod private;
