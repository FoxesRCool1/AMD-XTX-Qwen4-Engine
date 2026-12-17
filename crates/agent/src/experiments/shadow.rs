//! An advisory CPU worker per CLI, initialized only on the first eligible turn
//! (or an explicit doctor probe). Keep failures local and safe to log.
use super::*;
use decision::{Input, Worker};
use std::sync::OnceLock;

type Attempt<T> = std::result::Result<T, &'static str>;

pub struct Shadow {
    path: PathBuf,
    worker: OnceLock<Attempt<Worker>>,
}

impl Shadow {
    pub fn new(path: &Path) -> Self {
        Self {
            path: path.into(),
            worker: OnceLock::new(),
        }
    }

    pub fn worker(&self) -> Attempt<&Worker> {
        self.worker
            .get_or_init(|| {
                let assets = std::env::var_os("AMD_DECISION_ASSETS").ok_or("missing_assets")?;
                let bundle = decision::Bundle::load(&self.path, Path::new(&assets))
                    .map_err(|_| "bundle_unavailable")?;
                Worker::new(bundle).map_err(|_| "worker_unavailable")
            })
            .as_ref()
            .map_err(|&e| e)
    }

    pub fn propose(
        &self,
        s: &State,
        task: &str,
        config: &Value,
        opt: &Options,
        branch: &str,
        features: &Value,
    ) -> Value {
        let predict = || -> Attempt<decision::Decision> {
            let model = &config["ngram"];
            if model["primary_sha256"] != decision::QWEN
                || model["file_sha256"] != decision::PLE
                || model["template_sha256"] != decision::TEMPLATE
            {
                return Err("model_mismatch");
            }
            let mut x = input(s, task, opt.seconds, branch, opt.policy.check.as_deref())?;
            if s.binding.as_deref() != config["fingerprint"].as_str() {
                x.state[13] = None;
            }
            // Keep the frozen v1 input layout. Only its existing rate slots
            // have a compatible v2 meaning. Never infer eligibility.
            if features["version"] != 2
                || features["binding"] != config["fingerprint"]
                || features["cost"]["profile"] != config["performance_id"]
            {
                return Err("unbound_features");
            }
            for (slot, field) in [(18, "prefill_tps"), (19, "decode_tps")] {
                x.state[slot] = features["cost"][field]
                    .as_f64()
                    .map(|n| n as f32)
                    .filter(|n| n.is_finite() && *n > 0.);
            }
            self.worker()?
                .ask(x, Duration::from_millis(100))
                .map_err(|_| "prediction_unavailable")
        };
        match predict() {
            Ok(d) => json!({"mode":"shadow","proposal":d.proposal,"applied":false,
                "eligible":d.eligible,"reason":"shadow_only","truncated":d.truncated}),
            Err(reason) => json!({"mode":"shadow","applied":false,"eligible":false,
                "fallback":true,"reason":reason}),
        }
    }
}

// The current user message has already been appended. Only the previous
// instruction is encoded alongside it. No tool output or future observations.
fn input(s: &State, task: &str, seconds: u64, branch: &str, check: Option<&str>) -> Attempt<Input> {
    let previous = s
        .messages
        .iter()
        .rev()
        .skip(1)
        .find(|m| m["role"] == "user")
        .and_then(|m| m["content"].as_str());
    if !s.attachments.is_empty()
        || task.len() > 262144
        || previous.is_some_and(|p| p.len() > 262144)
    {
        return Err("unsupported_input");
    }
    let mut x = Input {
        text: task.into(),
        previous: previous.map(str::to_owned),
        ..Default::default()
    };
    let flag = |value: bool| Some(f32::from(value));
    let state = &mut x.state;
    state[0] = Some(s.turn as f32);
    state[1] = Some((s.counters.tools + s.counters.reused) as f32);
    if s.counters.tools == 0 {
        state[2..4].fill(Some(0.));
        state[10] = Some(0.);
    }
    let test = s.tests.last().filter(|t| t["valid"] == true);
    state[5] = flag(test.is_some());
    state[6] = flag(test.is_some() && s.status(branch)["current"] == true);
    state[7] = flag(test.is_some_and(|t| check.is_some() && t["scope"].as_str() == check));
    if let Some(t) = test {
        state[4] = flag(t["snapshot"] != workspace::fingerprint(&s.tree));
        state[8] = t["finished"]
            .as_u64()
            .and_then(|ms| stamp().checked_sub(ms))
            .map(|ms| ms as f32 / 1000.);
    }
    state[9] = flag(state[8].is_some());
    if s.counters.generated == 0 {
        state[11..13].fill(Some(0.));
    }
    // A previous cache hit says nothing about the next reusable prefix.
    state[13] = s.context["input"].as_u64().map(|n| n as f32);
    state[15] = Some(seconds as f32 * 1000.);
    state[23] = Some(0.);
    Ok(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_turn_matches_collect_initial() {
        let s = State {
            turn: 1,
            messages: vec![json!({"role":"user","content":"task"})].into(),
            ..State::default()
        };
        let x = input(&s, "task", 90, "main", None).unwrap();
        assert_eq!(x.text, "task");
        assert!(x.previous.is_none());
        assert_eq!(
            x.state,
            [
                Some(1.),
                Some(0.),
                Some(0.),
                Some(0.),
                None,
                Some(0.),
                Some(0.),
                Some(0.),
                None,
                Some(0.),
                Some(0.),
                Some(0.),
                Some(0.),
                None,
                None,
                Some(90000.),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(0.)
            ]
        );
    }

    #[test]
    fn distinguish_prior_user_and_valid_but_stale_evidence() {
        let mut s = State {
            turn: 2,
            messages: vec![
                json!({"role":"user","content":"original"}),
                json!({"role":"tool","content":"untrusted"}),
                json!({"role":"user","content":"next"}),
            ]
            .into(),
            ..State::default()
        };
        s.tests.push(
            json!({"branch":"main","snapshot":workspace::fingerprint(&s.tree),
            "valid":true,"scope":"python","finished":stamp()}),
        );
        let x = input(&s, "next", 5, "main", Some("python")).unwrap();
        assert_eq!(x.previous.as_deref(), Some("original"));
        assert_eq!(x.state[4..8], [Some(0.), Some(1.), Some(1.), Some(1.)]);
        assert_eq!(x.state[9], Some(1.));
        s.tree.insert("modified".into(), "new".into());
        let x = input(&s, "next", 5, "other", Some("node")).unwrap();
        assert_eq!(x.state[4..8], [Some(1.), Some(1.), Some(0.), Some(0.)]);
        s.tests[0]["valid"] = json!(false);
        let x = input(&s, "next", 5, "main", Some("python")).unwrap();
        assert_eq!(x.state[4..8], [None, Some(0.), Some(0.), Some(0.)]);
        assert_eq!(x.state[8], None);
    }
}
