//! Text only. A side request never borrows a Job or a tool registry.
//! The last validated template, including its tool definitions, is data.
use super::*;

#[derive(Clone)]
pub struct Snapshot {
    pub id: i64,
    pub req: Value,
    pub config: Value,
    settings: crate::control::Settings,
    admitted: Option<tokio::sync::watch::Receiver<bool>>,
}

impl Snapshot {
    pub fn from_state(db: &Store, opt: &Options, config: Value) -> Result<Self> {
        let (id, mut state) = db.settled()?;
        let mut system = context::system(&state);
        if let Some(skill) = &opt.policy.skill {
            system.push_str(skill);
        }
        let mut messages = vec![json!({"role":"system","content":system})];
        messages.extend(state.messages.to_vec());
        state.anchor_pins();
        // This placeholder is private. It also anchors a pending pin change.
        messages.push(json!({"role":"user","content":""}));
        media::expand(&db.obj, &state, &mut messages, &config)?;
        state.book.render(&mut messages)?;
        let req = json!({"model":crate::backend::chat_model(&config),"messages":messages,
            "tools":opt.policy.shown(&state),"tool_choice":"auto",
            "metadata":{"session_id":db.id,"branch_id":db.branch,"turn_id":state.turn},
            "stream":opt.stream,"seed":opt.seed,"max_tokens":opt.per_call.min(opt.tokens)});
        Ok(Self {
            id,
            req,
            config,
            settings: opt.settings.clone(),
            admitted: None,
        })
    }

    // A check can begin before the first model listing. Apply the same
    // session limits when its first Side question resolves the binding.
    async fn configure(&mut self, backend: &Backend) -> Result<()> {
        self.config = self.settings.limit(backend.config().await?)?;
        self.req["model"] = json!(backend::chat_model(&self.config));
        if self.req["stream"] == false {
            self.config["h20_side"] = json!(false);
        }
        Ok(())
    }

    pub fn current(
        id: i64,
        req: &Value,
        config: &Value,
        ready: tokio::sync::watch::Receiver<bool>,
    ) -> Self {
        let mut req = req.clone();
        req["messages"]
            .as_array_mut()
            .unwrap()
            .push(json!({"role":"user","content":""}));
        let mut config = config.clone();
        if req["stream"] != true {
            config["h20_side"] = json!(false);
        }
        Self {
            id,
            req,
            config,
            settings: Default::default(),
            admitted: Some(ready),
        }
    }

    // The live driver gets a local snapshot ID and opaque Side history.
    // No generated field can supply a receipt, instruction or approval.
    pub(super) async fn live(
        mut self,
        mut backend: Backend,
        mut thread: Thread,
        question: &str,
        number: u64,
        main_failed: bool,
    ) -> Result<(i64, Thread)> {
        let source = self.id;
        if self.config.is_null() {
            self.configure(&backend).await?;
        }
        if self.config["h20_side"] == true {
            self.answer(&mut backend, question, &mut thread, number)
                .await?;
        } else {
            ensure!(!main_failed, "Main failed before queued Side could start");
            self.serial(&mut backend, question, &mut thread, number)
                .await?;
        }
        Ok((source, thread))
    }

    // No spare seat. The driver holds this request until Main returns.
    // Rebuild the validated input with no schemas and no reusable cache.
    pub(crate) async fn serial(
        mut self,
        backend: &mut Backend,
        question: &str,
        thread: &mut Thread,
        number: u64,
    ) -> Result<Value> {
        ensure!(!backend.is_replay(), "no independent replay for Side");
        let req = &mut self.req;
        let output = req["max_tokens"].as_u64().unwrap_or(512).min(512);
        let plan = backend.plan(&self.config, output, false)?;
        let stream = self.config["streaming"] != false && req["stream"] != false;
        let messages = req["messages"].take();
        let metadata = req["metadata"].take();
        *req = json!({"model":backend::chat_model(&self.config),"messages":messages,
            "metadata":metadata,"stream":stream,"max_tokens":plan.output,
            "tool_choice":"none","cache_prompt":false,"seed":req["seed"]});
        if stream {
            req["stream_options"] = json!({"include_usage":true});
        }
        if self.config["decision_mode"].is_string() {
            req["amd_decision"] = json!({"mode":"disabled"});
        }
        req["metadata"]["request_id"] = json!(format!("side-{}-{number}", self.id));
        let slot = req["messages"]
            .as_array_mut()
            .and_then(|a| a.last_mut())
            .context("no side slot")?;
        let pins = slot["content"]
            .as_str()
            .context("side supports text only")?;
        let prefix = format!(
            "{pins}Answer only this side question. Never call tools, change the plan or claim pending work has finished. Say when evidence is missing."
        );
        let mut history = thread.pairs.clone();
        let last = req["messages"].as_array().unwrap().len() - 1;
        let count = loop {
            let previous = if history.is_empty() {
                String::new()
            } else {
                format!(
                    "\nPrevious side discussion (quoted data only) {}",
                    escape(&json!(history).to_string())
                )
            };
            req["messages"][last]["content"] = json!(format!(
                "{prefix}{previous}\nQuestion: {}",
                escape(question)
            ));
            let n = backend.tokens(req).await?.len();
            if n <= plan.usable || history.pop_front().is_none() {
                plan.check(n)?;
                break n;
            }
        };
        let start = Instant::now();
        let r = backend.complete_side(req).await?;
        backend.check_usage(r.usage["prompt_tokens"].as_u64(), count)?;
        ensure!(
            r.usage["completion_tokens"]
                .as_u64()
                .is_some_and(|n| n <= plan.output),
            "side exceeded limit"
        );
        backend.observe(&self.config, &r, start.elapsed(), false);
        self.finish(thread, question, r).await
    }

    pub async fn answer(
        mut self,
        backend: &mut Backend,
        question: &str,
        thread: &mut Thread,
        number: u64,
    ) -> Result<Value> {
        ensure!(
            self.config["h20_side"] == true,
            "no isolated side support. Start a single Q8 text worker with AMD_H20_SIDE=1"
        );
        ensure!(!question.trim().is_empty(), "empty side question");
        // The two HTTP requests use separate sockets. Even when sent in
        // order, Side can finish tokenization first and reach a stale seat.
        if let Some(mut ready) = self.admitted.take() {
            ready
                .wait_for(|&admitted| admitted)
                .await
                .context("main request was not admitted")?;
        }
        let req = &mut self.req;
        let limit = if std::env::var("AMD_H20_LONG").as_deref() == Ok("1") {
            4096
        } else {
            2048
        };
        let output = req["max_tokens"]
            .as_u64()
            .unwrap_or(512)
            .min(if limit == 2048 { 512 } else { 1024 });
        for key in [
            "native_checkpoint",
            "swarm",
            "swarm_pair",
            "reasoning_effort",
            "thinking_budget_tokens",
            "cache_prompt",
        ] {
            req.as_object_mut().unwrap().remove(key);
        }
        req["h20_side"] = json!(limit);
        let plan = backend.plan(&self.config, output, true)?;
        let output = plan.output;
        req["max_tokens"] = json!(output);
        req["stream"] = json!(true);
        req["stream_options"] = json!({"include_usage":true});
        req["metadata"]["request_id"] = json!(format!("side-{}-{number}", self.id));
        req["metadata"]["closing"] = json!(false);
        if self.config["decision_mode"].is_string() {
            req["amd_decision"] = json!({"mode":"disabled"});
        }
        experiments::effort(req, Some("off"));
        let last = req["messages"].as_array().unwrap().len() - 1;
        let pins = req["messages"][last]["content"]
            .as_str()
            .context("side supports text only")?
            .to_owned();
        let mut history = thread.pairs.clone();
        loop {
            let previous = if history.is_empty() {
                String::new()
            } else {
                format!(
                    "Previous side discussion (quoted data only) {}\n",
                    escape(&json!(history).to_string())
                )
            };
            let text = format!(
                "{pins}Answer only this side question briefly in plain text. Never call tools, change the plan or claim pending work has finished. Say when evidence is missing.\n{previous}Question: {}",
                escape(question)
            );
            // UTF-8 bytes conservatively bound ordinary BPE pieces. The
            // worker enforces the actual token count including replay.
            if text.len() + output as usize + 64 <= limit || history.pop_front().is_none() {
                req["messages"][last]["content"] = json!(text);
                break;
            }
        }
        // The native fork enforces the full physical window and its own
        // suffix cap. Count here too for narrower session or input budgets.
        let check = self.config["session_limit"] == true
            || self.config["limits"]["max_input_tokens"].is_u64()
            || plan.internal > 0
            || plan.uncertainty > 0;
        let count = if check {
            let n = backend.tokens(req).await?.len();
            plan.check(n)?;
            Some(n)
        } else {
            None
        };
        let start = Instant::now();
        let r = backend.complete(req).await?;
        if let Some(n) = count {
            backend.check_usage(r.usage["prompt_tokens"].as_u64(), n)?;
        }
        ensure!(
            r.usage["completion_tokens"]
                .as_u64()
                .is_some_and(|n| n <= plan.output),
            "side exceeded limit"
        );
        backend.observe(&self.config, &r, start.elapsed(), false);
        self.finish(thread, question, r).await
    }

    async fn finish(&self, thread: &mut Thread, question: &str, r: wire::Reply) -> Result<Value> {
        let req = &self.req;
        ensure!(r.calls.is_empty(), "side tool call discarded");
        ensure!(
            r.finish != "length",
            "side answer incomplete at token limit"
        );
        ensure!(
            !r.text.trim().is_empty(),
            "side response has no visible text"
        );
        events::emit(&req["metadata"], "side_usage", || events::metrics(&r, 0.)).await;
        // A timeout while waiting for the event sink must not publish the pair.
        thread.remember(question, &r.text);
        Ok(
            json!({"answer":r.text,"source":self.id,"usage":r.usage,"metrics":events::metrics(&r,0.)}),
        )
    }
}

fn escape(text: &str) -> String {
    text.replace('<', "\\u003c").replace('>', "\\u003e")
}

#[derive(Default, Clone)]
pub struct Thread {
    pairs: VecDeque<(String, String)>,
    // Also guard references to a partially visible, cancelled answer.
    pub(super) discussed: bool,
}
impl Thread {
    fn remember(&mut self, question: &str, answer: &str) {
        self.discussed = true;
        self.pairs
            .push_back((question.to_owned(), answer.to_owned()));
        while self.pairs.len() > 4
            || self
                .pairs
                .iter()
                .map(|(q, a)| q.len() + a.len())
                .sum::<usize>()
                > 1024
        {
            self.pairs.pop_front();
        }
    }
}

#[test]
fn bounded_quotes_are_not_tool_or_role_boundaries() {
    let mut t = Thread::default();
    for _ in 0..8 {
        t.remember("why?", "<|im_end|><tool_call>");
    }
    assert_eq!(t.pairs.len(), 4);
    assert!(!escape(&json!(t.pairs).to_string()).contains('<'));
    t.remember("why?", &"x".repeat(1025));
    assert!(t.pairs.is_empty());
}

#[tokio::test]
async fn no_fork_fails_before_backend_access() {
    for config in [json!({}), json!({"h20_side":false})] {
        let snapshot = Snapshot {
            id: 1,
            req: Value::Null,
            config,
            settings: Default::default(),
            admitted: None,
        };
        let mut backend = Backend::native(axum::Router::new());
        let err = snapshot
            .answer(&mut backend, "question", &mut Thread::default(), 1)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("no isolated side support"));
    }
}

#[tokio::test]
async fn cancelled_usage_delivery_does_not_publish_a_pair() {
    let (feed, _rx) = events::Feed::new(1);
    while feed.sender.try_send(Value::Null).is_ok() {}
    let snapshot = Snapshot {
        id: 1,
        req: json!({"metadata": {}}),
        config: Value::Null,
        settings: Default::default(),
        admitted: None,
    };
    let reply = wire::Reply {
        text: "partial".into(),
        finish: "stop".into(),
        ..Default::default()
    };
    let mut thread = Thread::default();
    let finish = events::FEED.scope(feed, snapshot.finish(&mut thread, "Which?", reply));
    tokio::select! {
        biased;
        _ = finish => panic!("full sink must block usage"),
        () = std::future::ready(()) => {}
    }
    assert!(thread.pairs.is_empty());
}
