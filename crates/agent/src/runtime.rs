use super::*;
use backend::Backend;
use inference::Failure;
use session::{State, Store};
use tools::Policy;
use workspace::fingerprint;

mod closing;
mod group;
mod recovery;
mod request;
mod reuse;
use closing::{Budget, Stop, until};
pub(crate) mod stable;

#[derive(Clone)]
pub struct Options {
    pub policy: Policy,
    pub rounds: u64,
    pub tokens: u64,
    pub seconds: u64,
    pub per_call: u64,
    pub stream: bool,
    pub effort: Option<String>,
    pub settings: control::Settings,
    pub seed: u32,
    pub stable_tool_results: bool,
    pub close_turns: bool,
    pub diagnostics: bool,
    pub reference: bool,
    pub experiments: experiments::Experiments,
    pub attachments: Vec<PathBuf>,
}
pub struct Job<'a> {
    pub opt: &'a Options,
    pub db: &'a mut Store,
    pub s: &'a mut State,
    pub backend: &'a mut Backend,
}
impl Job<'_> {
    pub async fn run(&mut self, task: &str, user_turn: bool) -> Result<Value> {
        ensure!(self.s.pending.is_none(), Failure::UncertainEffect);
        let cancel = self.db.cancel.clone();
        let _ = std::fs::remove_file(&cancel);
        let limit = self.opt.seconds;
        let result = tokio::select! {
            biased;
            _=signals::stop()=>Err(anyhow::Error::new(Failure::Cancelled)),
            _=async{while live::transferring() || (!live::stopped() && !cancel.exists()){tokio::time::sleep(Duration::from_millis(50)).await;}}=>Err(anyhow::Error::new(Failure::Cancelled)),
            _=tokio::time::sleep(Duration::from_secs(limit)), if !self.opt.close_turns =>Err(anyhow::Error::new(Failure::Timeout)),
            r=self.drive(task, user_turn)=>r,
        };
        if let Err(e) = &result {
            self.db.timing.stop_waiting(&Value::Null);
            self.s.ending = Some(
                if e.to_string() == "cancelled" {
                    "cancelled"
                } else {
                    "interrupted"
                }
                .into(),
            );
            self.interrupt_check(e)?;
            self.db
                .save(self.s, "interrupted", json!({"error":e.to_string()}), false)?;
        }
        self.db.finish_round();
        result
    }
    pub(crate) async fn drive(&mut self, task: &str, user_turn: bool) -> Result<Value> {
        let s = &mut *self.s;
        let db = &mut *self.db;
        let opt = self.opt;
        ensure!(s.pending.is_none(), Failure::UncertainEffect);
        ensure!(!task.trim().is_empty(), "empty task");
        s.close_turns = opt.close_turns && opt.policy.role.is_none();
        // A crash cannot write a terminal event. Keep the durable state
        // incomplete until the answer and its successful end commit together.
        s.ending = Some("unfinished".into());
        db.begin_round(0);
        let budget = Budget::new(opt, s);
        s.turn += 1;
        s.edit_handles = opt.policy.handles();
        s.repo_tools = opt.policy.repository();
        s.decision = Value::Null;
        if s.task.is_empty() {
            s.task = task.into();
        }
        s.anchor_for(task);
        s.messages.push(json!({"role":"user","content":task}));
        db.save(s, "user", json!({"instruction":task}), false)?;
        let mut turn = group::Turn::default();
        let Some(config) = until(budget.work, self.backend.config()).await else {
            return self
                .close(&budget, &Value::Null, 0, Stop::TIME, &turn.recovery)
                .await;
        };
        let mut config = opt.settings.limit(config?)?;
        let allow_decision = user_turn
            && !opt.reference
            && opt.effort.is_none()
            && config["reasoning_budget"].is_null();
        #[cfg(feature = "blink")]
        if allow_decision && let Some(shadow) = &opt.experiments.shadow {
            let plan = self
                .backend
                .plan(&config, opt.per_call.min(opt.tokens), false)?;
            let features = self.backend.controller_features(&config, opt, plan, None)?;
            s.decision = shadow.propose(s, task, &config, opt, &db.branch, &features);
            s.decision["controller"] = features;
            db.save(s, "decision", s.decision.clone(), false)?;
        }
        let original = fingerprint(&s.tree);
        let mut round = 0;
        while round <= opt.rounds {
            if live::switching() {
                live::correct(self.db, self.s).await?;
                live::boundary(self, None).await;
            }
            if live::refresh_model() {
                config = opt.settings.limit(self.backend.config().await?)?;
            }
            if round > 0 {
                self.db.begin_round(round);
            }
            let s = &mut *self.s;
            let remain =
                (opt.tokens - budget.reserve).saturating_sub(s.counters.generated - budget.before);
            if s.close_turns && (budget.expired() || remain == 0 || round == opt.rounds) {
                let stop = if budget.expired() {
                    Stop::TIME
                } else if remain == 0 {
                    Stop::Budget("generation budget")
                } else {
                    Stop::Budget("tool round limit")
                };
                return self
                    .close(&budget, &config, round, stop, &turn.recovery)
                    .await;
            }
            ensure!(remain > 0, "generation budget exhausted");
            live::correct(self.db, s).await?;
            let local = context::local_system(s.edit_handles, opt.policy.skill.as_deref(), &config);
            let system = if opt.policy.remote {
                "Solve the user's repository issue in the task environment. Use the supplied tools. Use focused searches and reuse earlier results. Edit once the cause is clear. Run focused tests first. Each command has up to 30 seconds. After a timeout, inspect partial effects and narrow the test. Stop once verified. Do not commit. Aim to finish in ten rounds. Report tests, failures and limitations."
            } else {
                &local
            };
            let messages = if round == 0
                && let Some(prepared) = &opt.experiments.prepared
                && prepared.first().is_some_and(|m| m["content"] == system)
                && prepared.get(1..) == Some(&s.messages[..])
            {
                prepared.clone()
            } else {
                let mut messages = vec![json!({"role":"system","content":system})];
                messages.extend_from_slice(&s.messages);
                messages
            };
            let tools = if config["text_only"] == true {
                ensure!(
                    !opt.policy.edit && !opt.policy.remote && opt.policy.role.is_none(),
                    "text-only adapter cannot perform an editing or delegated task"
                );
                json!([])
            } else {
                opt.policy
                    .route
                    .request(&opt.policy, s, self.db, &config, round)?
            };
            let mut req = json!({"model":crate::backend::chat_model(&config),"messages":null,"tools":null,"tool_choice":"auto",
                "stream":opt.stream,"stream_options":{"include_usage":true},"seed":opt.seed,"max_tokens":remain.min(opt.per_call)});
            req["messages"] = Value::Array(messages);
            req["tools"] = tools;
            opt.configure(&mut req);
            // Only one controller owns this turn, including template previews.
            if config["decision_mode"].is_string()
                && (!allow_decision || !s.decision.is_null() || round > 0)
            {
                req["amd_decision"] = json!({"mode":"disabled"});
            }
            turn.prepare(opt, self.db, s, round, &req, self.backend.is_replay());
            let submitted = Instant::now();
            let response = self.request(req, &config, round, budget.work, false).await;
            if response.as_ref().is_err_and(|e| e.is::<request::Replan>()) {
                if !live::switching() {
                    round += 1;
                }
                continue;
            }
            let Some(r) = response? else {
                return self
                    .close(&budget, &config, round + 1, Stop::TIME, &turn.recovery)
                    .await;
            };
            let s = &mut *self.s;
            let db = &mut *self.db;
            if live::switching() {
                continue;
            }
            if live::correct(db, s).await? {
                round += 1;
                continue;
            }
            if r.finish == "length" {
                db.save(s, "discard", json!({"reason":"length"}), false)?;
                return self
                    .close(
                        &budget,
                        &config,
                        round + 1,
                        Stop::Budget("response length limit"),
                        &turn.recovery,
                    )
                    .await;
            }
            if r.calls.is_empty() {
                let answer = json!({"role":"assistant","content":r.text});
                if !s.close_turns {
                    s.messages.push(answer.clone());
                }
                if fingerprint(&s.tree) != original
                    && opt.policy.check.is_some()
                    && !turn.reuse.checked()
                    && s.status(&db.branch)["current"] != true
                {
                    self.verify_until(None, budget.work).await?;
                }
                if budget.expired() {
                    self.db
                        .save(self.s, "discard", json!({"reason":"deadline"}), false)?;
                    return self
                        .close(&budget, &config, round + 1, Stop::TIME, &turn.recovery)
                        .await;
                }
                if self.s.close_turns {
                    self.s.messages.push(answer);
                }
                self.s.ending = None;
                let s = &*self.s;
                self.db.save(
                    s,
                    "turn",
                    json!({"elapsed_ms":budget.start.elapsed().as_millis()}),
                    true,
                )?;
                return Ok(
                    json!({"answer":r.text,"status":self.db.status(s),"diff":self.db.obj.diff(&s.base,&s.tree)?}),
                );
            }
            ensure!(round < opt.rounds, "tool round limit");
            let before = s.counters.tools;
            let input = r.usage["prompt_tokens"].as_u64();
            let stop = turn.group(self, r, round, &budget).await?;
            round += 1;
            if self.s.counters.tools > before
                && !self.backend.is_replay()
                && self.s.binding.as_deref() == config["fingerprint"].as_str()
            {
                self.backend.observe_tool(
                    &config,
                    input,
                    submitted.elapsed(),
                    opt.policy.pair_group.is_some(),
                );
            }
            if let Some(reason) = stop {
                self.db
                    .save(self.s, "discard", json!({"reason":"refused"}), false)?;
                return self
                    .close(&budget, &config, round, reason, &turn.recovery)
                    .await;
            }
            if let Some(question) = opt.policy.route.question() {
                return self.ask(question);
            }
        }
        bail!("round limit")
    }
    pub async fn check_with_cancel(
        &mut self,
        candidate: Option<&workspace::Tree>,
    ) -> Result<Value> {
        let cancel = self.db.cancel.clone();
        let _ = fs::remove_file(&cancel);
        let before = self.db.head;
        tokio::select! {
            _=signals::stop()=>{},
            _=async{while !live::stopped() && !cancel.exists(){tokio::time::sleep(Duration::from_millis(50)).await;}}=>{},
            r=self.verify_candidate(candidate)=>return r,
        }
        let error = anyhow::Error::new(Failure::Cancelled);
        if self.db.head != before {
            self.s.ending = Some("cancelled".into());
            self.interrupt_check(&error)?;
            self.db.save(
                self.s,
                "check_cancelled",
                json!({"error":"cancelled"}),
                true,
            )?;
        }
        Err(error)
    }

    // Dropping the local sandbox future kills the check. A killed writer,
    // a task pipe or an external tool can still have an unknown outcome.
    fn interrupt_check(&mut self, error: &anyhow::Error) -> Result<()> {
        if !self.opt.policy.remote
            && let Some(id) = self.s.pending.clone()
            && self.db.check_started(&id)?
        {
            let mut failed = json!({"valid":false,"passed":false,"error":error.to_string()});
            evidence(self.s, self.db, &id, &mut failed, None);
            self.s.pending = None;
        }
        Ok(())
    }
    pub async fn verify(&mut self) -> Result<Value> {
        self.verify_candidate(None).await
    }
    // The workflow's final snapshot stays private until all checks pass.
    // A crash before publication leaves the preceding tree and check_start.
    pub(crate) async fn verify_candidate(
        &mut self,
        candidate: Option<&workspace::Tree>,
    ) -> Result<Value> {
        self.verify_until(candidate, None).await
    }
    async fn verify_until(
        &mut self,
        candidate: Option<&workspace::Tree>,
        deadline: Option<Instant>,
    ) -> Result<Value> {
        ensure!(self.s.pending.is_none(), Failure::UncertainEffect);
        let which = self
            .opt
            .policy
            .check
            .as_deref()
            .context("requires --check")?;
        let id = format!("check-{}", self.db.head + 1);
        let s = &mut *self.s;
        s.pending = Some(id.clone());
        s.counters.checks += 1;
        self.db
            .save(s, "check_start", json!({"id":id,"scope":which}), false)?;
        let head = self.db.git_head();
        self.db.timing.begin_tool();
        let mut v = until(
            deadline,
            check::run(
                &self.db.obj,
                candidate.unwrap_or(&s.tree),
                &s.omitted,
                which,
                check::Local {
                    staging: &mut self.db.staging,
                    prepared: None,
                },
            ),
        )
        .await
        .unwrap_or_else(|| Err(anyhow::anyhow!("check deadline")))
        .unwrap_or_else(|e| json!({"error":e.to_string(),"passed":false}));
        self.db.timing.end_tool();
        evidence(s, self.db, &id, &mut v, head);
        s.pending = None;
        self.db
            .save(s, "check_end", v.clone(), candidate.is_none())?;
        Ok(v)
    }
}
fn evidence(s: &mut State, db: &Store, id: &str, v: &mut Value, head: Option<String>) {
    v["branch"] = json!(db.branch);
    // Do not attribute a check to a commit made while the child was running.
    v["git_head"] = json!(head.filter(|start| db.git_head().as_ref() == Some(start)));
    v["run"] = json!(id);
    v["commit"] = json!(db.head);
    s.tests.push(v.clone());
}
