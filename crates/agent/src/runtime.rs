use super::*;
use backend::Backend;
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
        ensure!(
            self.s.pending.is_none(),
            "unresolved effect, inspect /status then use /restore last"
        );
        let cancel = self.db.cancel.clone();
        let _ = std::fs::remove_file(&cancel);
        let limit = self.opt.seconds;
        let result = tokio::select! {
            biased;
            _=tokio::signal::ctrl_c()=>Err(anyhow::anyhow!("cancelled")),
            _=async{while !cancel.exists(){tokio::time::sleep(Duration::from_millis(50)).await;}}=>Err(anyhow::anyhow!("cancelled")),
            _=tokio::time::sleep(Duration::from_secs(limit)), if !self.opt.close_turns =>Err(anyhow::anyhow!("deadline exceeded")),
            r=self.drive(task, user_turn)=>r,
        };
        if let Err(e) = &result {
            self.db.timing.stop_waiting(&Value::Null);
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
        ensure!(
            s.pending.is_none(),
            "unresolved effect, inspect /status then use /restore last"
        );
        ensure!(!task.trim().is_empty(), "empty task");
        s.close_turns = opt.close_turns && opt.policy.role.is_none();
        s.ending = None;
        db.begin_round(0);
        let budget = Budget::new(opt, s);
        s.turn += 1;
        s.edit_handles = opt.policy.handles();
        s.repo_tools = opt.policy.repository();
        s.decision = Value::Null;
        if s.task.is_empty() {
            s.task = task.into();
        }
        s.anchor_pins();
        s.messages.push(json!({"role":"user","content":task}));
        db.save(s, "user", json!({"instruction":task}), false)?;
        let mut turn = group::Turn::default();
        let Some(config) = until(budget.work, self.backend.config()).await else {
            return self
                .close(&budget, &Value::Null, 0, Stop::TIME, &turn.recovery)
                .await;
        };
        let config = opt.settings.limit(config?)?;
        let allow_decision = user_turn
            && !opt.reference
            && opt.effort.is_none()
            && config["reasoning_budget"].is_null();
        #[cfg(feature = "blink")]
        if allow_decision && let Some(shadow) = &opt.experiments.shadow {
            s.decision = shadow.propose(s, task, &config, opt, &db.branch);
            db.save(s, "decision", s.decision.clone(), false)?;
        }
        let original = fingerprint(&s.tree);
        for round in 0..=opt.rounds {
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
            let mut local = context::system(s);
            if let Some(skill) = &opt.policy.skill {
                local.push_str(skill);
            }
            let system = if opt.policy.remote {
                "Solve the user's repository issue in the task environment. Use the supplied tools. Use focused searches and reuse earlier results. Edit once the cause is clear. Run focused tests first. Each command has up to 30 seconds. After a timeout, inspect partial effects and narrow the test. Stop once verified. Do not commit. Aim to finish in ten rounds. Report tests, failures and limitations."
            } else {
                &local
            };
            let messages = if round == 0
                && let Some(prepared) = &opt.experiments.prepared
            {
                prepared.clone()
            } else {
                let mut messages = vec![json!({"role":"system","content":system})];
                messages.extend(s.messages.clone());
                messages
            };
            let tools = opt
                .policy
                .route
                .request(&opt.policy, s, self.db, &config, round)?;
            let mut req = json!({"model":"amd-engine","messages":messages,"tools":tools,"tool_choice":"auto",
                "stream":opt.stream,"stream_options":{"include_usage":true},"seed":opt.seed,"max_tokens":remain.min(opt.per_call)});
            opt.configure(&mut req);
            // Only one controller owns this turn, including template previews.
            if config["decision_mode"].is_string()
                && (!allow_decision || !s.decision.is_null() || round > 0)
            {
                req["amd_decision"] = json!({"mode":"disabled"});
            }
            let Some(r) = self
                .request(req, &config, round, budget.work, false)
                .await?
            else {
                return self
                    .close(&budget, &config, round + 1, Stop::TIME, &turn.recovery)
                    .await;
            };
            let s = &mut *self.s;
            let db = &mut *self.db;
            if live::correct(db, s).await? {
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
            if let Some(reason) = turn.group(self, r, round, &budget).await? {
                self.db
                    .save(self.s, "discard", json!({"reason":"refused"}), false)?;
                return self
                    .close(&budget, &config, round + 1, reason, &turn.recovery)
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
            _=tokio::signal::ctrl_c()=>{},
            _=async{while !cancel.exists(){tokio::time::sleep(Duration::from_millis(50)).await;}}=>{},
            r=self.verify_candidate(candidate)=>return r,
        }
        let error = anyhow::anyhow!("cancelled");
        if self.db.head != before {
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
            evidence(self.s, self.db, &id, &mut failed);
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
        ensure!(
            self.s.pending.is_none(),
            "unresolved effect, inspect /status then use /restore last"
        );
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
        self.db.timing.begin_tool();
        let mut v = until(
            deadline,
            check::run(
                &self.db.obj,
                candidate.unwrap_or(&s.tree),
                &s.omitted,
                which,
                &mut self.db.staging,
            ),
        )
        .await
        .unwrap_or_else(|| Err(anyhow::anyhow!("check deadline")))
        .unwrap_or_else(|e| json!({"error":e.to_string(),"passed":false}));
        self.db.timing.end_tool();
        evidence(s, self.db, &id, &mut v);
        s.pending = None;
        self.db
            .save(s, "check_end", v.clone(), candidate.is_none())?;
        Ok(v)
    }
}
fn evidence(s: &mut State, db: &Store, id: &str, v: &mut Value) {
    v["branch"] = json!(db.branch);
    v["git_head"] = json!(db.git_head());
    v["run"] = json!(id);
    v["commit"] = json!(db.head);
    s.tests.push(v.clone());
}
