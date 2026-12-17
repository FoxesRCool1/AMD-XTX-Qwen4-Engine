//! Only a local chat with native warm-up needs to read a line while
//! another is pending. Dropping the warm request drops its CancelOnDrop.
use super::*;
use crate::inference::TokenCounter;
use std::io::{self, BufRead};
use tokio::sync::mpsc;

pub struct Lines {
    pub(crate) rx: Option<mpsc::Receiver<io::Result<String>>>,
    pending: Option<String>,
}

impl Lines {
    pub fn new(interruptible: bool) -> Result<Self> {
        let rx = if interruptible {
            let (tx, rx) = mpsc::channel(1);
            // Do not block runtime shutdown on a terminal read. The CLI
            // owns stdin until it exits. No background reader for task pipes.
            std::thread::Builder::new()
                .name("draft-input".into())
                .spawn(move || {
                    for line in io::stdin().lock().lines() {
                        if tx.blocking_send(line).is_err() {
                            break;
                        }
                    }
                })?;
            Some(rx)
        } else {
            None
        };
        Ok(Self { rx, pending: None })
    }

    pub async fn next(&mut self) -> Result<Option<String>> {
        if let Some(line) = self.pending.take() {
            return Ok(Some(line));
        }
        let line = if let Some(rx) = &mut self.rx {
            tokio::select! {
                line = rx.recv() => match line {
                    Some(line) => line?,
                    None => return Ok(None),
                },
                _ = signals::stop() => return Ok(None),
            }
        } else {
            let mut line = String::new();
            let _waiting = signals::Waiting::new();
            if io::stdin().read_line(&mut line)? == 0 {
                return Ok(None);
            }
            line
        };
        Ok(Some(line.trim().to_owned()))
    }

    async fn prepare(
        &mut self,
        work: impl Future<Output = Result<Draft>>,
    ) -> Result<Option<Draft>> {
        if self.rx.is_none() {
            return work.await.map(Some);
        }
        tokio::pin!(work);
        loop {
            tokio::select! {
                biased;
                _=signals::stop()=>return Ok(None),
                next=self.next()=>{
                    let Some(line) = next? else { return Ok(None); };
                    if line.is_empty() { continue; }
                    let submit = line == "/submit";
                    self.pending = Some(line);
                    if !submit { return Ok(None); }
                    // Ordered submission of this same draft. No other edits
                    // can replace a submitted turn while it finishes warming.
                    return tokio::select! {
                        _=signals::stop()=>Ok(None),
                        result=&mut work=>result.map(Some),
                    };
                },
                result=&mut work=>return result.map(Some),
            }
        }
    }

    pub async fn draft(
        &mut self,
        job: &mut Job<'_>,
        text: &str,
        slot: &mut Option<Draft>,
    ) -> Result<Value> {
        *slot = self.prepare(job.draft(text)).await?;
        Ok(match slot {
            Some(d) => json!({"draft":true,"prefill_tokens":d.ids.len()}),
            None => json!({"draft":false,"cancelled":true,"prefill_tokens":0}),
        })
    }
}

pub struct Draft {
    pub source: i64,
    pub binding: Option<String>,
    pub prepared: Option<Vec<Value>>,
    pub text: String,
    pub ids: Vec<u32>,
}

impl Experiments {
    // A mismatch must never reuse the warmed prefix. Continue the
    // submitted turn once, with the freshly rendered IDs in a cold session.
    pub fn discard_mismatch(&self, req: &mut Value, ids: &[u32], config: &Value) -> bool {
        if self
            .expected
            .as_ref()
            .is_some_and(|(binding, warm)| config["fingerprint"] != *binding || warm != ids)
        {
            req["cache_prompt"] = json!(false);
            return true;
        }
        false
    }
}

impl Job<'_> {
    async fn draft(&mut self, text: &str) -> Result<Draft> {
        let exp = &self.opt.experiments;
        ensure!(
            exp.draft_context || exp.draft_prefill,
            "draft mode disabled"
        );
        ensure!(
            !self.opt.policy.remote && self.s.attachments.is_empty(),
            "local text only"
        );
        ensure!(!text.trim().is_empty(), "empty draft");
        ensure!(self.s.pending.is_none(), "resolve pending effects first");
        ensure!(
            !exp.draft_prefill || self.backend.is_native(),
            "draft prefill requires native"
        );
        let mut draft = Draft {
            source: self.db.head,
            binding: None,
            text: text.into(),
            prepared: None,
            ids: Vec::new(),
        };
        // Status questions and explicit reruns bypass generation at submit.
        if !self.opt.reference && history::direct(text).is_some() {
            return Ok(draft);
        }
        let mut system = context::system_for(self.opt.policy.handles());
        if let Some(skill) = &self.opt.policy.skill {
            system.push_str(skill);
        }
        let mut messages = vec![json!({"role":"system","content":system})];
        messages.extend(self.s.messages.to_vec());
        messages.push(json!({"role":"user","content":text}));
        if !exp.draft_prefill {
            draft.prepared = Some(messages);
            return Ok(draft);
        }
        if exp.draft_context {
            draft.prepared = Some(messages.clone());
        }
        let config = self.opt.settings.limit(self.backend.config().await?)?;
        if config["text_only"] == true {
            return Ok(draft);
        }
        let mut req = json!({"model":crate::backend::chat_model(&config),"messages":messages,"tools":self.opt.policy.shown(self.s),
            "tool_choice":"auto","max_tokens":1,"temperature":0,"seed":self.opt.seed,
            "amd_decision":{"mode":"disabled"}});
        self.opt.configure(&mut req);
        let mut projected = self.s.clone();
        projected.anchor_for(text);
        projected
            .book
            .render(req["messages"].as_array_mut().unwrap())?;
        let mut prefix = self.db.prefix.clone();
        let mut ids = self
            .backend
            .token_ids(&req, prefix.enabled(&config))
            .await?;
        let usable = self
            .backend
            .plan(
                &config,
                self.opt.per_call.min(self.opt.tokens),
                self.opt.reference,
            )?
            .usable;
        // Compaction can write archives. Defer that entire operation until
        // submit, and never warm a prefix we already know will change.
        if usable == 0
            || ids.len() > usable
            || (!self.opt.reference && context::reduces(ids.len(), usable))
        {
            return Ok(draft);
        }
        if !self.opt.reference {
            let mut projected = self.s.clone();
            projected
                .messages
                .push(json!({"role":"user","content":text}));
            if let Some((with_quote, _)) = context::recall::surface(
                &self.db.obj,
                &projected,
                self.backend,
                &mut req,
                usable,
                prefix.enabled(&config),
            )
            .await?
            {
                ids = with_quote;
            }
        }
        if !self.backend.draft_benefit(&config, ids.len())? {
            return Ok(draft);
        }
        draft.binding = config["fingerprint"].as_str().map(str::to_owned);
        // One private sample, never interpreted as an answer or tool call.
        self.backend.warm(&req).await?;
        draft.ids = ids;
        Ok(draft)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn only_a_full_token_match_allows_warm_reuse() {
        let mut req = json!({"seed":11});
        let config = json!({"fingerprint":"original"});
        let mut exp = Experiments::default();
        assert!(!exp.discard_mismatch(&mut req, &[4, 5], &config));
        exp.expected = Some(("original".into(), vec![4, 5]));
        assert!(exp.discard_mismatch(
            &mut req.clone(),
            &[4, 5],
            &json!({"fingerprint":"replacement"})
        ));
        assert!(!exp.discard_mismatch(&mut req, &[4, 5], &config));
        assert_eq!(req, json!({"seed":11}));
        for changed in [vec![4, 6], vec![4], vec![4, 5, 6]] {
            let mut cold = req.clone();
            assert!(exp.discard_mismatch(&mut cold, &changed, &config));
            assert_eq!(cold, json!({"seed":11,"cache_prompt":false}));
        }
    }

    struct InFlight<'a>(&'a Cell<bool>);
    impl Drop for InFlight<'_> {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }

    #[tokio::test]
    async fn editing_or_closing_drops_an_inflight_request() {
        for next in [Some("/draft new"), Some("/status"), None] {
            let (tx, rx) = mpsc::channel(1);
            let mut lines = Lines {
                rx: Some(rx),
                pending: None,
            };
            let dropped = Cell::new(false);
            let work = async {
                let _guard = InFlight(&dropped);
                if let Some(line) = next {
                    tx.try_send(Ok(line.into())).unwrap();
                }
                drop(tx);
                std::future::pending().await
            };
            let result = tokio::time::timeout(Duration::from_secs(2), lines.prepare(work))
                .await
                .unwrap();
            assert!(result.unwrap().is_none());
            assert!(dropped.get());
            assert_eq!(lines.next().await.unwrap().as_deref(), next);
        }
    }

    #[tokio::test]
    async fn queued_submit_waits_for_the_same_draft() {
        let (tx, rx) = mpsc::channel(1);
        let mut lines = Lines {
            rx: Some(rx),
            pending: None,
        };
        tx.try_send(Ok("/submit".into())).unwrap();
        let value = lines
            .prepare(async {
                tokio::task::yield_now().await;
                Ok(Draft {
                    source: 0,
                    binding: None,
                    text: "accepted".into(),
                    ids: vec![1, 2],
                    prepared: None,
                })
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(value.text, "accepted");
        assert_eq!(lines.next().await.unwrap().as_deref(), Some("/submit"));
        assert!(Lines::new(false).unwrap().rx.is_none());
    }
}
