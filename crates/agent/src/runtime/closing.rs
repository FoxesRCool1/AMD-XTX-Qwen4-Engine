//! Bounds for a single user turn, including its last, tool-free request.
use super::*;

pub(super) struct Budget {
    pub start: Instant,
    pub work: Option<Instant>,
    pub end: Instant,
    pub reserve: u64,
    pub before: u64,
}

impl Budget {
    pub fn new(opt: &Options, s: &State) -> Self {
        let start = Instant::now();
        let limit = Duration::from_secs(opt.seconds);
        let end = start + limit;
        let grace = (limit / 5).min(Duration::from_secs(5));
        Self {
            start,
            work: s.close_turns.then_some(end - grace),
            end,
            reserve: if s.close_turns {
                512.min(opt.tokens).min(opt.per_call)
            } else {
                0
            },
            before: s.counters.generated,
        }
    }

    pub fn expired(&self) -> bool {
        self.work.is_some_and(|at| Instant::now() >= at)
    }
}

pub(super) async fn until<T>(at: Option<Instant>, future: impl Future<Output = T>) -> Option<T> {
    match at {
        None => Some(future.await),
        Some(time) if Instant::now() >= time => None,
        Some(time) => tokio::time::timeout_at(time.into(), future).await.ok(),
    }
}

#[derive(Clone, Copy)]
pub(super) enum Stop {
    Blocked(&'static str),
    Budget(&'static str),
}

impl Stop {
    pub const TIME: Self = Self::Budget("deadline");
    pub const REPEAT: Self = Self::Blocked("repeated tool failure");
    pub const INVALID: Self = Self::Blocked("invalid tool calls");
}

// Never publish arbitrary model prose about verification. The model can
// choose a useful next step, but every factual sentence comes from the store.
const NEXT: [&str; 3] = [
    "Review the changes against the task.",
    "Inspect the last tool result before retrying.",
    "Run a focused check on the current files.",
];

impl Job<'_> {
    fn summary(&self, reason: &str, record: &recovery::Recovery) -> String {
        let s = &*self.s;
        let status = self.db.status(s);
        let changed = if self.opt.policy.remote {
            format!(
                "{} successful patch calls and {} successful terminal commands. The resulting task files are unknown",
                record.patches, record.commands
            )
        } else {
            let count = s
                .tree
                .iter()
                .filter(|(p, v)| s.base.get(*p) != Some(*v))
                .count();
            match count {
                0 => "no isolated changes".into(),
                1 => "one isolated file differs from the original snapshot".into(),
                _ => format!("{count} isolated files differ from the original snapshot"),
            }
        };
        let (checked, unverified) = if status["current"] == true {
            let scope = status["check"]["scope"].as_str().unwrap_or("local");
            if status["check"]["passed"] == true {
                (
                    format!("{scope} check passed on this snapshot"),
                    "anything outside that check",
                )
            } else {
                (
                    format!("{scope} check failed on this snapshot"),
                    "the requested result",
                )
            }
        } else {
            ("no current check evidence".into(), "the requested result")
        };
        let failed = match record.failed {
            0 => "no tool executions failed".into(),
            1 => "one tool execution failed".into(),
            n => format!("{n} tool executions failed"),
        };
        format!(
            "Changed — {changed}.\nChecked — {checked}.\nFailed — {failed}. The turn stopped because of the {reason}.\nUnverified — {unverified}."
        )
    }

    pub(super) async fn close(
        &mut self,
        budget: &Budget,
        config: &Value,
        round: u64,
        stop: Stop,
        record: &recovery::Recovery,
    ) -> Result<Value> {
        let (ending, reason) = match stop {
            Stop::Blocked(reason) => ("blocked", reason),
            Stop::Budget(reason) => ("budget", reason),
        };
        ensure!(
            self.s.close_turns && self.s.pending.is_none(),
            "unresolved effect"
        );
        ensure!(!self.db.cancel.exists(), "cancelled");
        let facts = self.summary(reason, record);
        let prompt = format!(
            "End the turn without tools. Copy the following report exactly. Append one final line chosen verbatim from {} as the most useful next step.\n\n{facts}",
            json!(NEXT)
        );
        let mut req = json!({"model":crate::backend::chat_model(config),"max_tokens":budget.reserve,
            "stream":self.opt.stream,"stream_options":{"include_usage":true},"seed":self.opt.seed,
            "messages":[{"role":"user","content":prompt}]});
        self.opt.configure(&mut req);
        if config["decision_mode"].is_string() {
            req["amd_decision"] = json!({"mode":"disabled"});
        }
        let reply = self
            .request(req, config, round, Some(budget.end), true)
            .await?;
        ensure!(!self.db.cancel.exists(), "cancelled");
        // The checkout, HEAD or artifact could change while generating.
        let mut answer = self.summary(reason, record);
        let selected = reply.as_ref().and_then(|r| {
            if !r.calls.is_empty() || r.finish != "stop" || facts != answer {
                return None;
            }
            let line = r.text.trim().strip_prefix(&facts)?.trim();
            NEXT.iter().position(|&s| s == line)
        });
        if let Some(i) = selected {
            answer.push('\n');
            answer.push_str(NEXT[i]);
        }
        let s = &mut *self.s;
        s.ending = Some(ending.into());
        s.messages
            .push(json!({"role":"assistant","content":answer}));
        self.db.save(
            s,
            "turn",
            json!({"elapsed_ms":budget.start.elapsed().as_millis(),
            "status":ending,"reason":reason,"failures":record.failed,"next":selected}),
            true,
        )?;
        Ok(
            json!({"answer":answer,"status":self.db.status(s),"diff":self.db.obj.diff(&s.base,&s.tree)?}),
        )
    }
}
