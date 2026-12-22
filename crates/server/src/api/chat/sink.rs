use super::*;
use crate::worker::PromptProgress;

/// Tells the worker that nobody reads the answer any more (the connection is gone).
pub(super) struct CancelOnDrop(pub(super) Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub(super) enum Msg {
    Progress(PromptProgress),
    Delta(Delta),
    Done {
        stats: Box<GenStats>,
        reasoning_tokens: usize,
        stop: Option<String>,
        reason: &'static str,
    },
    Failed(Failure),
}

/// The worker-side end of one chat request.
pub(super) struct ChatSink {
    pub(super) app: Arc<App>,
    pub(super) task: u64,
    pub(super) return_progress: bool,
    pub(super) text: TextStream,
    /// Exclude the newline inserted before a forced close. Zero without a known close token.
    pub(super) reasoning_limit: usize,
    pub(super) tx: UnboundedSender<Msg>,
    pub(super) _slot: Admission,
    pub(super) finished: bool,
    pub(super) diagnostic: Option<Value>,
}

impl Drop for ChatSink {
    fn drop(&mut self) {
        // A dead worker drops its receiver (including queued jobs), and a
        // failed send returns the job. Neither path calls Sink::finish.
        if !self.finished {
            self.app.slots.finish(self.task);
            self.app.stopped.store(true, Ordering::Release);
            self.app.metrics.complete(None, false);
        }
    }
}

impl Sink for ChatSink {
    fn has_stop_strings(&self) -> bool {
        self.text.has_stop_strings()
    }

    fn assigned(&mut self, seat: usize, p: PromptProgress) {
        self.app.slots.assign(self.task, seat, p);
        if self.return_progress {
            let _ = self.tx.send(Msg::Progress(p));
        }
    }

    fn decoding(&mut self, seats: &[usize]) {
        self.app.slots.decoding(self.task, seats);
    }

    fn prompt_progress(&mut self, p: PromptProgress) {
        self.app.slots.progress(self.task, p);
        if self.return_progress {
            let _ = self.tx.send(Msg::Progress(p));
        }
    }

    fn tokens(&mut self, toks: &[u32]) -> bool {
        self.app.slots.tokens(self.task, toks.len());
        let d = self.text.push_tokens(&self.app.tok, self.app.visible(toks));
        if !d.is_empty() && self.tx.send(Msg::Delta(d)).is_err() {
            return false;
        }
        !self.text.stopped() && !self.tx.is_closed()
    }

    fn finish(mut self: Box<Self>, result: Result<GenStats, Failure>) {
        let result = result.and_then(|stats| {
            if self.text.invalid_call(stats.eog) {
                Err(Failure::Internal(
                    "invalid tool call in model output".into(),
                ))
            } else {
                Ok(stats)
            }
        });
        self.finished = true;
        self.app.slots.finish(self.task);
        if let Some(mut data) = self.diagnostic.take() {
            if let Ok(stats) = &result {
                data["prompt_tokens"] = json!(stats.prompt_n);
                data["generated_tokens"] = json!(stats.predicted_n);
                data["reused_tokens"] = json!(stats.cache_n);
                data["queue_ms"] = json!(stats.queue_s * 1000.);
            }
            data["outcome"] = json!(if result.is_err() {
                "failed"
            } else if self.tx.is_closed() {
                "disconnected"
            } else {
                "finished"
            });
            eprintln!("{data}");
        }
        self.app
            .metrics
            .complete(result.as_ref().ok(), self.tx.is_closed());
        match result {
            Ok(stats) => {
                // finish() drains incomplete text and resets the tool parser.
                let reason = finish_reason(&stats, self.text.stopped(), self.text.tool_calls() > 0);
                let d = self.text.finish();
                if !d.is_empty() {
                    let _ = self.tx.send(Msg::Delta(d));
                }
                let _ = self.tx.send(Msg::Done {
                    reason,
                    stats: Box::new(stats),
                    reasoning_tokens: self.text.reasoning_tokens().min(self.reasoning_limit),
                    stop: self.text.stop_sequence().map(str::to_owned),
                });
            }
            Err(f) => {
                let _ = self.tx.send(Msg::Failed(f));
            }
        }
    }
}

pub(super) fn diagnostic(
    app: &App,
    id: &str,
    budget: Option<usize>,
    anthropic: bool,
) -> Option<Value> {
    (app.config["diagnostics"] == true).then(|| {
        json!({
            "schema":1,"request_id":id,"route":if anthropic {"messages"} else {"chat_completions"},
            "reason":"inference_requested","reasoning_budget":budget,
            "compaction":null,"agent_count":null,"queue_ms":null,
            "prompt_tokens":null,"generated_tokens":null,"reused_tokens":null,
            "fallback":app.config["decision_fallback"]
        })
    })
}
