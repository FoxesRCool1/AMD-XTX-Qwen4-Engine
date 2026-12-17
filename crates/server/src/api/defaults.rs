//! What the command line sets for requests that leave it out: sampling values (`--temp` …), a
//! thinking budget (`--reasoning-budget`) and a system message for a request without tools
//! (`--no-tools-note`).

use crate::worker::Sampling;
use serde_json::{Value, json};
use std::borrow::Cow;

/// Qwen4 GGUF sampling hints describe thinking mode. Plain answers and forced tool calls
/// have separate presets. Ignore malformed or unsupported hints one field at a time.
pub(super) fn thinking_defaults(m: &model::gguf::Model) -> Sampling {
    let float = |key| m.kv_f64(key).ok().map(|n| n as f32);
    thinking_preset(
        float("general.sampling.temp"),
        float("general.sampling.top_p"),
        m.kv_u64("general.sampling.top_k").ok(),
    )
}

fn thinking_preset(temp: Option<f32>, top_p: Option<f32>, top_k: Option<u64>) -> Sampling {
    let card = Sampling::THINKING;
    Sampling {
        temp: temp
            .filter(|&t| t.is_finite() && t >= 0.0)
            .unwrap_or(card.temp),
        top_p: top_p.filter(|&p| p > 0.0 && p <= 1.0).unwrap_or(card.top_p),
        top_k: top_k
            .filter(|k| (1..=64).contains(k))
            .map_or(card.top_k, |k| k as i32),
        ..card
    }
}

impl super::App {
    /// Settings before per-request overrides, shared by request preparation and reporting.
    pub fn sampling_defaults(&self, thinking: bool, forced_call: bool) -> Sampling {
        let mut preset = if thinking {
            self.thinking
        } else {
            Sampling::PLAIN
        };
        if !thinking && forced_call {
            // Avoid penalizing repeated quotes and braces in structured output.
            preset.present = 0.0;
        }
        self.defaults.apply(preset)
    }
}

/// `--temp`, `--top-p`, `--top-k`, `--presence-penalty`; `None` keeps the model card's default.
#[derive(Clone, Copy, Debug, Default)]
pub struct SamplingOverrides {
    pub temp: Option<f32>,
    pub top_p: Option<f32>,
    pub top_k: Option<i32>,
    pub present: Option<f32>,
}

impl SamplingOverrides {
    /// `d` with every set value in its place. A value in the request still wins over the result.
    pub(super) fn apply(&self, d: Sampling) -> Sampling {
        Sampling {
            temp: self.temp.unwrap_or(d.temp),
            top_p: self.top_p.unwrap_or(d.top_p),
            top_k: self.top_k.unwrap_or(d.top_k),
            present: self.present.unwrap_or(d.present),
            ..d
        }
    }
}

/// Without it the model now and then acts as an agent that has none: it writes "let me read the
/// files", makes up a call and its output as text, and never does the task.
const NO_TOOLS_NOTE: &str = "You have no tools in this conversation: you cannot open files, run \
commands or browse. Do not write tool calls or invent their output. Do the task from the text in this \
conversation, and say what you could not check.";

/// The messages with [`NO_TOOLS_NOTE`] in front, if the note is `wanted` and the request has no
/// system message of its own; else the messages as they are.
pub(super) fn with_note(msgs: &[Value], wanted: bool) -> Cow<'_, [Value]> {
    let system = |m: &Value| {
        matches!(
            m.get("role").and_then(Value::as_str),
            Some("system" | "developer")
        )
    };
    if !wanted || msgs.iter().any(system) {
        return Cow::Borrowed(msgs);
    }
    let note = json!({"role": "system", "content": NO_TOOLS_NOTE});
    Cow::Owned(std::iter::once(note).chain(msgs.iter().cloned()).collect())
}

/// The thinking budget of a request: its own `thinking_budget_tokens` (negative: unlimited), else the
/// server's `default`, cut to three quarters of `max_tokens`.
pub(super) fn think_budget(
    req: &Value,
    default: Option<usize>,
    max_tokens: usize,
) -> Result<Option<usize>, &'static str> {
    match req.get("thinking_budget_tokens") {
        None | Some(Value::Null) => Ok(default.map(|n| n.min(max_tokens - max_tokens / 4))),
        v => crate::budget::parse(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thinking_hints_are_validated_and_overridden_independently() {
        let hints = thinking_preset(Some(0.6), Some(0.85), Some(32));
        assert_eq!((hints.temp, hints.top_p, hints.top_k), (0.6, 0.85, 32));
        let cli = SamplingOverrides {
            temp: Some(0.0),
            ..Default::default()
        };
        assert_eq!(cli.apply(hints), Sampling { temp: 0.0, ..hints });
        assert_eq!(
            thinking_preset(Some(f32::NAN), None, Some(99)),
            Sampling::THINKING
        );
        assert_eq!(
            thinking_preset(None, Some(1.1), Some(10)),
            Sampling {
                top_k: 10,
                ..Sampling::THINKING
            }
        );
    }

    #[test]
    fn unset_keeps_the_default() {
        let d = SamplingOverrides::default().apply(Sampling::PLAIN);
        assert_eq!(d.temp, Sampling::PLAIN.temp);
        assert_eq!(d.top_k, Sampling::PLAIN.top_k);
        assert_eq!(d.present, Sampling::PLAIN.present);
    }

    #[test]
    fn set_replaces_only_that_field() {
        let o = SamplingOverrides {
            present: Some(0.0),
            top_k: Some(40),
            ..Default::default()
        };
        let d = o.apply(Sampling::PLAIN);
        assert_eq!((d.present, d.top_k), (0.0, 40));
        assert_eq!(d.temp, Sampling::PLAIN.temp);
        assert_eq!(d.top_p, Sampling::PLAIN.top_p);
    }

    #[test]
    fn default_budget_leaves_room() {
        let none = json!({});
        assert_eq!(think_budget(&none, Some(32768), 32768), Ok(Some(24576)));
        assert_eq!(think_budget(&none, Some(32768), 200_000), Ok(Some(32768)));
        assert_eq!(think_budget(&none, Some(32768), 1), Ok(Some(1)));
        assert_eq!(think_budget(&none, None, 32768), Ok(None));
        // the request's own value wins, also one that asks for no limit
        let own = json!({"thinking_budget_tokens": 30000});
        assert_eq!(think_budget(&own, Some(32768), 32768), Ok(Some(30000)));
        let off = json!({"thinking_budget_tokens": -1});
        assert_eq!(think_budget(&off, Some(32768), 32768), Ok(None));
    }

    #[test]
    fn note_only_when_wanted_and_without_a_system_message() {
        let user = [json!({"role": "user", "content": "hi"})];
        let got = with_note(&user, true);
        assert_eq!(got[0]["content"], NO_TOOLS_NOTE);
        assert_eq!(got[1], user[0]);
        assert_eq!(*with_note(&user, false), user);
        for role in ["system", "developer"] {
            let msgs = [json!({"role": role, "content": "x"}), user[0].clone()];
            assert_eq!(*with_note(&msgs, true), msgs);
        }
    }
}
