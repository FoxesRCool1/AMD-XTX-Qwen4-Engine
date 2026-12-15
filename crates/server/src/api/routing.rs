//! Optional, stateless pre-template recommendation. All explicit controls take precedence.
use super::*;
use decision::{Bundle, Input, Worker};
use std::path::PathBuf;
use template::Effort;

pub(super) struct Controller {
    mode: String,
    worker: Worker,
}

impl App {
    pub fn init_controller(&mut self, model: &model::gguf::Model) {
        self.disable_controller();
        let mode = std::env::var("AMD_DECISION").unwrap_or_default();
        if mode.is_empty() || mode == "disabled" {
            return;
        }
        let mode = if mode == "auto" {
            "advise".into()
        } else {
            mode
        };
        let init = || -> decision::Result<Controller> {
            if !matches!(mode.as_str(), "shadow" | "advise" | "enforce") {
                return Err("unknown mode".into());
            }
            let assets = PathBuf::from(std::env::var_os("AMD_DECISION_ASSETS").unwrap_or_default());
            let dir =
                PathBuf::from(std::env::var_os("AMD_DECISION_BUNDLE").ok_or("missing bundle")?);
            let tpl = model
                .kv_str("tokenizer.chat_template")
                .map_err(|_| "no template")?;
            if decision::sha(tpl.as_bytes()) != decision::TEMPLATE
                || self.config["ngram"]["primary_sha256"] != decision::QWEN
                || self.config["ngram"]["file_sha256"] != decision::PLE
            {
                return Err("unsupported template or weights (requires --hash-weights)".into());
            }
            let bundle = Bundle::load(&dir, &assets)?;
            if mode == "enforce" && !bundle.candidate() {
                return Err("diagnostic only".into());
            }
            Ok(Controller {
                mode,
                worker: Worker::new(bundle)?,
            })
        };
        match init() {
            Ok(c) => {
                eprintln!("decision ready mode={} scope=request", c.mode);
                self.config["decision_mode"] = json!(c.mode);
                self.controller = Some(c);
            }
            Err(e) => eprintln!("decision failed, using server defaults: {e}"),
        }
    }

    pub fn disable_controller(&mut self) {
        self.controller = None;
        if let Some(config) = self.config.as_object_mut() {
            config.remove("decision_mode");
        }
    }
}

fn input(req: &Value, msgs: &[Value]) -> Option<Input> {
    if req["amd_decision"]["mode"] == "disabled"
        || [
            "thinking",
            "reasoning_effort",
            "thinking_budget_tokens",
            "reasoning",
            "continue_final_message",
        ]
        .iter()
        .any(|k| !req[*k].is_null())
        || !req["chat_template_kwargs"]["enable_thinking"].is_null()
        || !req["chat_template_kwargs"]["reasoning_effort"].is_null()
        || !matches!(&req["tool_choice"], Value::Null) && req["tool_choice"] != "auto"
        || msgs.last()?["role"] != "user"
        || msgs.iter().any(|m| m["content"].is_array())
    {
        return None;
    }
    let mut users = msgs.iter().rev().filter(|m| m["role"] == "user");
    let text = users.next()?["content"].as_str()?;
    let previous = users.next().and_then(|m| m["content"].as_str());
    if text.is_empty() || text.len() > 262144 || previous.is_some_and(|p| p.len() > 262144) {
        return None;
    }
    let mut x = Input {
        text: text.to_owned(),
        previous: previous.map(str::to_owned),
        ..Default::default()
    };
    x.state[0] = Some(msgs.iter().filter(|m| m["role"] == "user").count() as f32);
    x.state[1] = Some(msgs.iter().filter(|m| m["role"] == "tool").count() as f32);
    x.state[23] = Some(0.);
    // Explicit, local one-shot coding experiments. Telemetry only influences abstention.
    // Never use client assertions as evidence for status answers.
    let ctx = &req["amd_decision"];
    if ctx["kind"] == "coding"
        && ctx["language"] == "en"
        && x.state[0] == Some(1.)
        && x.state[1] == Some(0.)
        && ctx["initial"] == true
        && ctx["evidence_required"] == false
    {
        let telemetry = ctx["telemetry"].as_array()?;
        if telemetry.len() != 7 {
            return None;
        }
        for (i, t) in telemetry.iter().enumerate() {
            let v = t.as_f64()? as f32;
            if !v.is_finite() || v < 0. || (matches!(i, 0..=3 | 5) && v == 0.) {
                return None;
            }
            x.state[16 + i] = Some(v);
        }
        x.state[23] = Some(1.);
    }
    Some(x)
}

pub(super) fn select(
    app: &App,
    req: &Value,
    msgs: &[Value],
    explicit: Option<Effort>,
) -> Option<Effort> {
    let Some(c) = app.controller.as_ref() else {
        return explicit;
    };
    if explicit.is_some() || app.reasoning_budget.is_some() {
        return explicit;
    }
    let x = input(req, msgs)?;
    match c.worker.ask(x, Duration::from_millis(10)) {
        Ok(d) => {
            let apply = c.mode == "enforce" && d.eligible;
            eprintln!(
                "decision mode={} scope=request proposal={} apply={} reason={} truncated={:?}",
                c.mode,
                d.proposal,
                apply,
                if d.eligible {
                    "validated"
                } else {
                    "unverified_or_missing_state"
                },
                d.truncated
            );
            if apply {
                return Effort::parse(&d.proposal).ok();
            }
        }
        Err(e) => eprintln!("decision fallback: {e}"),
    }
    explicit
}

#[test]
fn respects_controls_and_tool_results() {
    let msgs = [
        json!({"role":"user","content":"read"}),
        json!({"role":"tool","content":"result"}),
    ];
    assert!(input(&json!({}), &msgs).is_none());
    for r in [
        json!({"amd_decision":{"mode":"disabled"}}),
        json!({"thinking_budget_tokens":0}),
        json!({"thinking":{"type":"enabled"}}),
        json!({"chat_template_kwargs":{"enable_thinking":true}}),
        json!({"tool_choice":"required"}),
    ] {
        assert!(input(&r, &msgs[..1]).is_none());
    }
    let r = json!({"reasoning_effort":null});
    assert_eq!(input(&r, &msgs[..1]).unwrap().state[23], Some(0.));
    let mut r = json!({"amd_decision":{"kind":"coding","language":"en","initial":true,
        "evidence_required":false,"telemetry":[900,12000,5000,300,0,1,0]}});
    assert_eq!(input(&r, &msgs[..1]).unwrap().state[23], Some(1.));
    r["amd_decision"]["language"] = json!("unknown");
    assert_eq!(input(&r, &msgs[..1]).unwrap().state[23], Some(0.));
}
