//! Optional, model-free PTY fixture. It uses the real plan and controller,
//! and owns a fresh local Git topology for exactly one synthetic job.
use super::*;
mod changes;
mod git;
use tokio::sync::Notify;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Operation {
    Commit,
    Merge,
    Test,
    Push,
    Release,
    Observe,
    MergeDevelop,
    RepairTest,
    Later,
    PublishLater,
}

pub struct Demo {
    repo: git::Repo,
    gate: Notify,
    case: String,
}

impl Demo {
    pub fn open(line: &str, plan: &mut plan::Plan) -> Result<Option<Self>> {
        let Some(case) = line.strip_prefix("/h20-demo ") else {
            return Ok(None);
        };
        ensure!(
            matches!(
                case,
                "green"
                    | "later"
                    | "red"
                    | "diverge"
                    | "changed"
                    | "retarget"
                    | "timeout"
                    | "bad-commit"
                    | "post-update"
                    | "ambiguous"
                    | "late"
                    | "other-tree"
                    | "stop"
                    | "compact"
                    | "repair-red"
                    | "develop"
                    | "release"
                    | "release-exists"
                    | "release-failed"
            ),
            "unknown demo case"
        );
        let repo = git::Repo::new()?;
        plan.steps[0].operation = Some(Operation::Commit);
        plan.steps[0].instruction = format!("Commit synthetic feature in {}/one", repo.0.display());
        let merge = plan.add(u64::MAX, Intent::Append, "Merge feature into main", vec![0])?;
        plan.steps[merge].operation = Some(Operation::Merge);
        Ok(Some(Self {
            repo,
            gate: Notify::new(),
            case: case.to_string(),
        }))
    }

    fn push(j: &Journal) -> Option<usize> {
        j.plan
            .borrow()
            .steps
            .iter()
            .position(|s| s.operation == Some(Operation::Push) && s.phase == Phase::Pending)
    }

    pub fn input(&self, j: &Journal, n: u64, line: &str) -> Result<String> {
        let lower = line.to_lowercase();
        let s = lower.trim_end_matches(['.', '!']);
        if router::route(line, Mode::Explicit, false)[0].0 == Intent::Stop {
            j.stop()?;
            self.gate.notify_one();
            return Ok("Dispatch locked".into());
        }
        ensure!(!j.stopped() || s == "/proceed", "stopped");
        if let Some(response) = self.change(j, n, s)? {
            return Ok(response);
        }
        match s {
            "/proceed" => {
                self.gate.notify_one();
                Ok("Gate released".into())
            }
            "/status" | "wie weit bist du?" => Ok(j.summary().to_string()),
            "push danach auch noch"
            | "ach ja, push danach auch noch"
            | "auch pushen"
            | "/append push origin"
            | "/append push" => {
                ensure!(
                    self.case != "ambiguous" || s == "/append push origin",
                    "Choose one remote before push (origin or other). No effect."
                );
                let id = j.write(|p| {
                    ensure!(
                        p.steps[1].operation == Some(Operation::Merge),
                        "target changed"
                    );
                    if let Some(i) = p
                        .steps
                        .iter()
                        .position(|s| s.operation == Some(Operation::Push))
                    {
                        ensure!(p.steps[i].phase == Phase::Pending, "push no longer pending");
                        p.seen.insert(n);
                        return Ok(i);
                    }
                    ensure!(
                        matches!(
                            p.steps[1].phase,
                            Phase::Pending | Phase::Started | Phase::Completed
                        ),
                        "merge unavailable"
                    );
                    let i = p.add(
                        n,
                        Intent::Append,
                        "Push merge.result_oid to origin refs/heads/main",
                        vec![1],
                    )?;
                    p.steps[i].operation = Some(Operation::Push);
                    Ok(i)
                })?;
                Ok(format!("Push of main after merge saved as step {id}"))
            }
            "lass vor dem push die tests laufen"
            | "teste vorher noch"
            | "/append test before push" => {
                let push = Self::push(j).context("no pending push")?;
                let id = j.write(|p| {
                    if let Some(i) = p
                        .steps
                        .iter()
                        .position(|s| s.operation == Some(Operation::Test))
                    {
                        p.seen.insert(n);
                        return Ok(i);
                    }
                    let i = p.before(n, push, "Test merge.result_oid")?;
                    p.steps[i].operation = Some(Operation::Test);
                    Ok(i)
                })?;
                Ok(format!("Test saved as step {id} before push {push}"))
            }
            "doch nicht pushen" => {
                j.cancel(Self::push(j).context("push absent or already started, check outcome")?)?;
                Ok("Push withdrawn".into())
            }
            _ => bail!("Unclear demo instruction. No effect."),
        }
    }

    async fn dispatch(
        &self,
        j: &Journal,
        op: Operation,
        base: &str,
        merged: &str,
    ) -> Result<String> {
        let r = &self.repo;
        ensure!(!j.stopped(), "stopped");
        match op {
            Operation::Commit => r.commit(j, &self.gate, self.case == "bad-commit").await,
            Operation::Merge | Operation::MergeDevelop => {
                let target = if op == Operation::Merge {
                    "main"
                } else {
                    "develop"
                };
                r.read("one", &["switch", target]).await?;
                r.verify(base, target).await?;
                ensure!(!j.stopped(), "stopped");
                let oid = j.plan.borrow().steps[0]
                    .oid
                    .clone()
                    .context("missing commit")?;
                r.read("one", &["merge", "--no-ff", "--no-edit", &oid])
                    .await?;
                r.head().await
            }
            Operation::Observe => r.remote().await,
            Operation::Later | Operation::PublishLater => self.later(j, op, merged).await,
            Operation::Release => self.release(j, merged).await,
            Operation::Test | Operation::RepairTest => {
                r.verify(merged, "main").await?;
                if self.case == "timeout" {
                    let mut test = tokio::process::Command::new("/usr/bin/sleep");
                    test.arg("1")
                        .env_clear()
                        .current_dir(&r.0)
                        .kill_on_drop(true);
                    tokio::time::timeout(Duration::from_millis(10), test.status())
                        .await
                        .context("test timeout")??;
                    bail!("timeout fixture did not time out")
                }
                let passed = r.read("one", &["show", &format!("{merged}:value")]).await? == "green";
                if !passed && op == Operation::RepairTest {
                    return self.repair_once(j, merged).await;
                }
                ensure!(passed, "test failed");
                Ok(merged.into())
            }
            Operation::Push => {
                {
                    let p = j.plan.borrow();
                    let step = &p.steps[j.active.get()];
                    ensure!(
                        step.after.contains(&1)
                            && step
                                .after
                                .iter()
                                .all(|&id| p.steps[id].oid.as_deref() == Some(merged)),
                        "prerequisite OID changed"
                    );
                }
                match self.case.as_str() {
                    "diverge" => {
                        r.read("two", &["commit", "--allow-empty", "-m", "concurrent"])
                            .await?;
                        r.read("two", &["push", "origin", "HEAD:refs/heads/main"])
                            .await?;
                    }
                    "changed" => {
                        r.read("one", &["commit", "--allow-empty", "-m", "later"])
                            .await?;
                    }
                    "retarget" => {
                        r.read("one", &["remote", "set-url", "origin", "../two"])
                            .await?;
                    }
                    "other-tree" => {
                        fs::rename(r.0.join("one"), r.0.join("original"))?;
                        std::os::unix::fs::symlink(r.0.join("two"), r.0.join("one"))?;
                    }
                    _ => {}
                }
                r.publish(j, base, merged, self.case == "ambiguous").await?;
                if self.case == "release-exists" {
                    fs::write(r.0.join("release-v1"), merged)?;
                }
                if matches!(self.case.as_str(), "post-update" | "late") {
                    notice(j, 0, "barrier", "Updated before acknowledgement").await;
                    tokio::time::timeout(Duration::from_secs(30), self.gate.notified()).await?;
                }
                Ok(merged.into())
            }
        }
    }

    pub async fn run(&self, j: &Journal, head: i64) -> Result<Value> {
        let base = self
            .repo
            .create(matches!(self.case.as_str(), "red" | "repair-red"))
            .await?;
        if self.case == "develop" {
            self.repo.read("one", &["branch", "develop", &base]).await?;
        }
        if self.case == "release-failed" {
            self.repo
                .read(
                    "origin.git",
                    &["config", "receive.hideRefs", "refs/heads/main"],
                )
                .await?;
        }
        if self.case == "ambiguous" {
            self.repo
                .read("one", &["remote", "add", "other", "../origin.git"])
                .await?;
        }
        let mut merged = String::new();
        loop {
            let id = j.active.get();
            let op = j.plan.borrow().steps[id]
                .operation
                .context("not a fixture step")?;
            let result = self.dispatch(j, op, &base, &merged).await;
            let phase = match &result {
                Ok(oid) => {
                    if matches!(op, Operation::Merge | Operation::MergeDevelop) {
                        merged = oid.clone();
                    }
                    j.write(|p| {
                        p.steps[id].oid = Some(oid.clone());
                        Ok(())
                    })?;
                    Phase::Completed
                }
                Err(_) if j.stopped() => Phase::Cancelled,
                Err(_)
                    if matches!(op, Operation::Push | Operation::PublishLater)
                        || (op == Operation::Test && self.case == "timeout") =>
                {
                    Phase::Unknown
                }
                Err(_) => Phase::Failed,
            };
            j.complete(phase, head)?;
            if self.case == "later"
                && phase == Phase::Completed
                && matches!(op, Operation::Push | Operation::Later)
            {
                notice(
                    j,
                    0,
                    "barrier",
                    &format!("{op:?} awaiting new authorization"),
                )
                .await;
                tokio::time::timeout(Duration::from_secs(30), self.gate.notified()).await?;
            }
            if self.case == "compact" && op == Operation::Merge {
                notice(j, 0, "barrier", "Merged before test reservation").await;
                tokio::time::timeout(Duration::from_secs(30), self.gate.notified()).await?;
            }
            let reason = result.err().map(|e| e.to_string()).unwrap_or_default();
            notice(
                j,
                j.message(id),
                "settled",
                &format!("{op:?} {phase:?} {reason}"),
            )
            .await;
            if j.next()?.is_none() {
                break;
            }
        }
        let remote = self.repo.remote().await?;
        // Keep the fixture alive for the independent observer.
        notice(j, 0, "observed", &format!("Remote observed {remote}")).await;
        if !j.stopped() || self.case == "stop" {
            tokio::time::timeout(Duration::from_secs(30), self.gate.notified()).await?;
        }
        Ok(json!({"answer":"Demo ended","live":j.summary(),"remote":remote,"base":base}))
    }
}

// An interrupted fixture may leave a started reservation after updating
// the bare remote. Observe the exact ref without launching Git or retrying.
pub(super) fn observe(mut report: Value, plan: &plan::Plan) -> Value {
    let observed = || -> Option<Value> {
        let commit = plan.steps.first()?;
        if commit.operation != Some(Operation::Commit) {
            return None;
        }
        let push = plan
            .steps
            .iter()
            .find(|s| s.operation == Some(Operation::Push) && s.phase == Phase::Started)?;
        let merge = plan.steps.get(1)?;
        if !push.after.contains(&1)
            || merge.operation != Some(Operation::Merge)
            || merge.phase != Phase::Completed
        {
            return None;
        }
        let want = merge.oid.as_ref()?;
        let id = commit
            .instruction
            .strip_prefix("Commit synthetic feature in /tmp/h20-demo-")?
            .strip_suffix("/one")?;
        if !id.bytes().all(|c| c.is_ascii_digit() || c == b'-') {
            return None;
        }
        let path = PathBuf::from(format!("/tmp/h20-demo-{id}/origin.git/refs/heads/main"));
        if path.canonicalize().ok()? != path || fs::metadata(&path).ok()?.len() > 65 {
            return None;
        }
        let oid = fs::read_to_string(path).ok()?;
        let oid = oid.trim();
        if !matches!(oid.len(), 40 | 64) || !oid.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        Some(json!({"remote_oid":oid,"target_reached":oid==want,"retry":false}))
    };
    if let Some(value) = observed() {
        report["observation"] = value;
    }
    report
}
