//! Durable, serial DAG. A process restart leaves reservations visible.
//! Never infer that an interrupted external effect is safe to repeat.
use super::*;
mod resume;
use router::Intent;
use rusqlite::{Connection, params};
use std::cell::RefCell;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Pending,
    Started,
    Applied,
    Completed,
    Failed,
    Cancelled,
    Unknown,
    Blocked,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Step {
    #[cfg(feature = "h20-demo")]
    #[serde(default)]
    pub operation: Option<demo::Operation>,
    #[cfg(feature = "h20-demo")]
    #[serde(default)]
    pub oid: Option<String>,
    pub message: u64,
    pub intent: Intent,
    pub instruction: String,
    pub phase: Phase,
    pub after: Vec<usize>,
    pub result: Option<i64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Plan {
    pub revision: u64,
    pub stopped: bool,
    pub steps: Vec<Step>,
    pub seen: BTreeSet<u64>,
}

impl Plan {
    // A replay cannot grant new authority. Extra edges added since the
    // first delivery (such as a required test) must remain in force.
    fn same_request(&self, id: usize, intent: Intent, text: &str, after: &[usize]) -> bool {
        let step = &self.steps[id];
        step.intent == intent
            && step.instruction == text
            && after.iter().all(|edge| step.after.contains(edge))
    }

    fn outcome(&self) -> &'static str {
        let has = |phase| self.steps.iter().any(|s| s.phase == phase);
        if has(Phase::Unknown) {
            "unknown"
        } else if self.stopped {
            "stopped"
        } else if has(Phase::Failed) || has(Phase::Blocked) {
            "blocked"
        } else if has(Phase::Started) || has(Phase::Applied) || has(Phase::Pending) {
            "in progress"
        } else if has(Phase::Cancelled) {
            "withdrawn steps"
        } else {
            "completed"
        }
    }

    pub fn valid(&self) -> bool {
        let mut done = BTreeSet::new();
        loop {
            let before = done.len();
            for (id, s) in self.steps.iter().enumerate() {
                if s.after.iter().all(|i| done.contains(i)) {
                    done.insert(id);
                }
            }
            if before == done.len() {
                return done.len() == self.steps.len();
            }
        }
    }

    pub(super) fn add(
        &mut self,
        message: u64,
        intent: Intent,
        instruction: &str,
        after: Vec<usize>,
    ) -> Result<usize> {
        ensure!(!self.stopped, "job is stopped");
        ensure!(
            self.steps.len() < 256 && instruction.len() <= 8192,
            "job input limit"
        );
        if !self.seen.insert(message) {
            return self
                .steps
                .iter()
                .position(|s| s.message == message)
                .filter(|&id| self.same_request(id, intent, instruction, &after))
                .context("message already used for a different action");
        }
        if intent == Intent::Append
            && let Some(i) = self.steps.iter().position(|s| {
                s.intent == intent
                    && s.phase == Phase::Pending
                    && s.instruction == instruction
                    && s.after == after
            })
        {
            return Ok(i);
        }
        let id = self.steps.len();
        self.steps.push(Step {
            #[cfg(feature = "h20-demo")]
            operation: None,
            #[cfg(feature = "h20-demo")]
            oid: None,
            message,
            intent,
            instruction: instruction.to_owned(),
            phase: Phase::Pending,
            after,
            result: None,
        });
        Ok(id)
    }

    // Insert while preserving all of the old prerequisites. The caller
    // publishes this clone only after validating the complete graph.
    pub(super) fn before(
        &mut self,
        message: u64,
        target: usize,
        instruction: &str,
    ) -> Result<usize> {
        let step = self.steps.get(target).context("unknown target")?;
        if self.seen.contains(&message) {
            // Replaying an insert must never create a new dependency.
            return step
                .after
                .iter()
                .copied()
                .find(|&id| {
                    let old = &self.steps[id];
                    old.message == message
                        && old.intent == Intent::Append
                        && old.instruction == instruction
                })
                .context("message already used for a different action");
        }
        ensure!(
            step.phase == Phase::Pending && step.intent == Intent::Append,
            "target is not a pending append"
        );
        let id = self.add(message, Intent::Append, instruction, step.after.clone())?;
        ensure!(id != target, "cannot insert a step before itself");
        if !self.steps[target].after.contains(&id) {
            self.steps[target].after.push(id);
        }
        Ok(id)
    }

    fn propagate(&mut self) {
        while let Some(i) = self.steps.iter().position(|s| {
            s.phase == Phase::Pending
                && s.after.iter().any(|&i| {
                    matches!(
                        self.steps[i].phase,
                        Phase::Failed | Phase::Cancelled | Phase::Blocked | Phase::Unknown
                    )
                })
        }) {
            self.steps[i].phase = Phase::Blocked;
        }
    }

    fn reserve(&mut self, id: usize) -> Result<()> {
        ensure!(!self.stopped, "job is stopped");
        let s = self.steps.get(id).context("unknown action")?;
        ensure!(
            s.phase == Phase::Pending
                && s.after
                    .iter()
                    .all(|i| self.steps[*i].phase == Phase::Completed),
            "action unavailable or dependency incomplete"
        );
        self.steps[id].phase = Phase::Started;
        Ok(())
    }
}

pub struct Journal {
    pub(super) db: Connection,
    pub job: i64,
    pub(super) plan: RefCell<Plan>,
    pub snapshot: RefCell<Option<side::Snapshot>>,
    pub pins: RefCell<session::State>,
    pub floor: usize,
    pub active: std::cell::Cell<usize>,
    pub branch: String,
    pub session: String,
    #[cfg(feature = "h20-demo")]
    pub demo: Option<demo::Demo>,
}

impl Journal {
    pub fn open(db: &Store, line: &str, state: &session::State) -> Result<Self> {
        let conn = Connection::open(db.obj.0.parent().unwrap().join("history.sqlite"))?;
        conn.execute_batch("CREATE TABLE IF NOT EXISTS live_jobs(id INTEGER PRIMARY KEY, branch TEXT, head INTEGER);
             CREATE TABLE IF NOT EXISTS live_plan(job INTEGER, revision INTEGER, body TEXT NOT NULL, PRIMARY KEY(job,revision));")?;
        if let Some(args) = line.strip_prefix("/live-resume ") {
            return Self::resume(db, state, conn, args);
        }
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO live_jobs(branch,head) VALUES(?,?)",
            params![db.branch, db.head],
        )?;
        let id = tx.last_insert_rowid();
        let mut plan = Plan::default();
        plan.add(0, Intent::Queue, "", vec![])?;
        #[cfg(feature = "h20-demo")]
        let demo = demo::Demo::open(line, &mut plan)?;
        plan.reserve(0)?;
        tx.execute(
            "INSERT INTO live_plan VALUES(?,0,?)",
            params![id, serde_json::to_string(&plan)?],
        )?;
        tx.commit()?;
        Ok(Self {
            db: conn,
            job: id,
            plan: RefCell::new(plan),
            snapshot: Default::default(),
            active: Default::default(),
            floor: 0,
            branch: db.branch.clone(),
            session: db.id.clone(),
            pins: RefCell::new(state.pin_copy()),
            #[cfg(feature = "h20-demo")]
            demo,
        })
    }

    pub fn write<T>(&self, change: impl FnOnce(&mut Plan) -> Result<T>) -> Result<T> {
        let mut candidate = self.plan.borrow().clone();
        let output = change(&mut candidate)?;
        ensure!(candidate.valid(), "invalid plan edge or cycle");
        candidate.propagate();
        candidate.revision += 1;
        // An identical revision is rejected by the primary key before publication.
        self.db.execute(
            "INSERT INTO live_plan VALUES(?,?,?)",
            params![
                self.job,
                candidate.revision as i64,
                serde_json::to_string(&candidate)?
            ],
        )?;
        self.plan.replace(candidate);
        Ok(output)
    }

    pub fn enqueue(&self, message: u64, intent: Intent, text: &str) -> Result<usize> {
        let after = if intent == Intent::Append {
            vec![self.active.get()]
        } else {
            vec![]
        };
        self.write(|p| p.add(message, intent, text, after))
    }

    pub fn message(&self, id: usize) -> u64 {
        self.plan.borrow().steps[id].message
    }

    pub fn complete(&self, phase: Phase, head: i64) -> Result<()> {
        self.write(|p| {
            let active = self.active.get();
            let step = &mut p.steps[active];
            ensure!(step.phase == Phase::Started, "action already settled");
            step.phase = phase;
            step.result = Some(head);
            for s in &mut p.steps {
                if s.phase == Phase::Applied {
                    s.phase = phase;
                    s.result = Some(head);
                }
            }
            Ok(())
        })
    }

    pub fn stop(&self) -> Result<()> {
        self.write(|p| {
            p.stopped = true;
            Ok(())
        })
    }
    pub fn stopped(&self) -> bool {
        self.plan.borrow().stopped
    }
    pub fn pending(&self) -> Option<(usize, String)> {
        self.plan
            .borrow()
            .steps
            .iter()
            .enumerate()
            .skip(self.floor)
            .find(|(_, s)| {
                matches!(s.intent, Intent::Steer | Intent::Pin) && s.phase == Phase::Pending
            })
            .map(|(i, s)| (i, s.instruction.clone()))
    }
    pub fn summary(&self) -> Value {
        let p = self.plan.borrow();
        json!({"job":self.job,"revision":p.revision,"stopped":p.stopped,"outcome":p.outcome(),
            "steps":p.steps.iter().enumerate().map(|(id,s)|json!({"id":id,"kind":s.intent,"state":s.phase,"after":s.after,"message":s.message})).collect::<Vec<_>>()})
    }
    pub fn cancel(&self, id: usize) -> Result<()> {
        self.write(|p| {
            let s = p.steps.get_mut(id).context("unknown action")?;
            ensure!(
                s.phase == Phase::Pending,
                "action already started or terminal"
            );
            s.phase = Phase::Cancelled;
            Ok(())
        })
    }
    pub fn next(&self) -> Result<Option<(usize, String)>> {
        if self.stopped() {
            return Ok(None);
        }
        let choice = {
            let p = self.plan.borrow();
            [Intent::Pin, Intent::Steer, Intent::Append, Intent::Queue]
                .into_iter()
                .find_map(|intent| {
                    p.steps
                        .iter()
                        .enumerate()
                        .skip(self.floor)
                        .find(|(_, s)| {
                            s.phase == Phase::Pending
                                && s.intent == intent
                                && s.after
                                    .iter()
                                    .all(|i| p.steps[*i].phase == Phase::Completed)
                        })
                        .map(|(i, s)| (i, s.instruction.clone()))
                })
        };
        if let Some((id, _)) = &choice {
            self.write(|p| p.reserve(*id))?;
            self.active.set(*id);
        }
        if choice.is_none() && self.floor > 0 {
            self.stop()?;
        }
        Ok(choice)
    }

    pub fn latest(db: &Store, job: Option<i64>) -> Result<Value> {
        let conn = Connection::open(db.obj.0.parent().unwrap().join("history.sqlite"))?;
        let (id, body): (i64, String) = conn
            .query_row(
                "SELECT job,body FROM live_plan JOIN live_jobs ON live_jobs.id=live_plan.job
             WHERE branch=? AND (? IS NULL OR job=?) ORDER BY job DESC,revision DESC LIMIT 1",
                params![db.branch, job, job],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .context("no live plan on this branch")?;
        let plan: Plan = serde_json::from_str(&body)?;
        let report = json!({"job":id,"plan":plan,"recovery":"Inspect started actions before retry. No automatic replay."});
        #[cfg(feature = "h20-demo")]
        let report = demo::observe(report, &plan);
        Ok(report)
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
