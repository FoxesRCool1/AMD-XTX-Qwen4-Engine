//! Additional actions for the disposable Git fixture. These use fixed
//! local paths and never accept command arguments from the model.
use super::*;
use std::io::Write;

impl Demo {
    pub(super) fn change(&self, j: &Journal, n: u64, s: &str) -> Result<Option<String>> {
        let response = match s {
            "/append commit later" | "/append push later" if self.case == "later" => {
                let (prior, op, text) = if s == "/append commit later" {
                    (
                        Operation::Push,
                        Operation::Later,
                        "Commit and test a new local revision",
                    )
                } else {
                    (
                        Operation::Later,
                        Operation::PublishLater,
                        "Push the tested later revision",
                    )
                };
                let id = j.write(|p| {
                    let source = p
                        .steps
                        .iter()
                        .position(|v| v.operation == Some(prior) && v.phase == Phase::Completed)
                        .context("missing completed prerequisite")?;
                    ensure!(
                        !p.steps
                            .iter()
                            .any(|v| v.operation == Some(op) && v.phase != Phase::Pending),
                        "already dispatched"
                    );
                    let id = p.add(n, Intent::Append, text, vec![source])?;
                    p.steps[id].operation = Some(op);
                    Ok(id)
                })?;
                format!("{op:?} saved as step {id}")
            }
            "wie weit bist du und push danach auch noch?" => {
                let status = j.summary();
                let ack = self.input(j, n, "push danach auch noch")?;
                format!("Job {} in progress. {ack}", status["job"])
            }
            "/queue observe" => {
                let id = j.write(|p| {
                    let id = p.add(n, Intent::Queue, "Observe the bare main ref", vec![])?;
                    p.steps[id].operation = Some(Operation::Observe);
                    Ok(id)
                })?;
                format!("Independent observation saved as step {id}")
            }
            "/append release v1" => {
                let push = Self::push(j).context("no pending push")?;
                let id = j.write(|p| {
                    let id = p.add(n, Intent::Append, "Local fake release v1", vec![push])?;
                    p.steps[id].operation = Some(Operation::Release);
                    Ok(id)
                })?;
                format!("Local release saved as step {id} after push {push}")
            }
            "/steer merge into develop" if self.case == "develop" => {
                j.write(|p| {
                    ensure!(p.steps[1].phase == Phase::Pending, "merge already started");
                    for step in &mut p.steps[2..] {
                        if step.intent == Intent::Append && step.phase == Phase::Pending {
                            step.phase = Phase::Cancelled;
                        }
                    }
                    p.steps[1].operation = Some(Operation::MergeDevelop);
                    p.steps[1].instruction = "Merge feature into develop locally".into();
                    p.seen.insert(n);
                    Ok(())
                })?;
                "Target changed to develop. Prior tests and push cancelled.".to_owned()
            }
            "/steer repair once if red" if self.case == "repair-red" => {
                j.write(|p| {
                    let test = p
                        .steps
                        .iter_mut()
                        .find(|s| s.operation == Some(Operation::Test) && s.phase == Phase::Pending)
                        .context("no pending test")?;
                    test.operation = Some(Operation::RepairTest);
                    test.instruction
                        .push_str(". On failure try one local repair and retest.");
                    p.seen.insert(n);
                    Ok(())
                })?;
                "One repair and retest authorized".to_owned()
            }
            _ => return Ok(None),
        };
        Ok(Some(response))
    }

    pub(super) async fn later(&self, j: &Journal, op: Operation, merged: &str) -> Result<String> {
        let source = {
            let p = j.plan.borrow();
            let [id] = p.steps[j.active.get()].after.as_slice() else {
                bail!("missing prerequisite")
            };
            p.steps[*id]
                .oid
                .clone()
                .context("missing verified object")?
        };
        let r = &self.repo;
        if op == Operation::PublishLater {
            ensure!(source != merged, "unchanged revision");
            r.publish(j, merged, &source, false).await?;
            return Ok(source);
        }
        r.verify(merged, "main").await?;
        ensure!(
            source == merged && r.remote().await? == merged && !j.stopped(),
            "changed base"
        );
        r.read("one", &["commit", "--allow-empty", "-m", "later revision"])
            .await?;
        let oid = r.head().await?;
        r.verify(&oid, "main").await?;
        ensure!(
            r.read("one", &["show", &format!("{oid}:value")]).await? == "green",
            "red"
        );
        Ok(oid)
    }

    pub(super) async fn repair_once(&self, j: &Journal, merged: &str) -> Result<String> {
        self.repo.verify(merged, "main").await?;
        ensure!(!j.stopped(), "stopped");
        let value = self.repo.0.join("one/value");
        let mut audit = fs::File::create_new(self.repo.0.join("repair.log"))?;
        writeln!(audit, "attempt")?;
        fs::write(&value, "still red")?;
        let ok = fs::read_to_string(value)? == "green";
        writeln!(audit, "retest {ok}")?;
        ensure!(ok, "retest failed after one repair");
        // Even a green edit would need a new tested and authorized object.
        bail!("repair changed tree, new commit authorization required")
    }

    pub(super) async fn release(&self, j: &Journal, merged: &str) -> Result<String> {
        let id = j.active.get();
        {
            let p = j.plan.borrow();
            let [push] = p.steps[id].after.as_slice() else {
                bail!("missing push prerequisite")
            };
            let step = &p.steps[*push];
            ensure!(
                step.phase == Phase::Completed
                    && step.operation == Some(Operation::Push)
                    && step.oid.as_deref() == Some(merged),
                "wrong release object"
            );
        }
        ensure!(
            self.repo.remote().await? == merged && !j.stopped(),
            "release blocked"
        );
        let path = self.repo.0.join("release-v1");
        match fs::File::create_new(&path) {
            Ok(mut file) => {
                file.write_all(merged.as_bytes())?;
                fs::write(self.repo.0.join("release-created"), merged)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                ensure!(fs::read_to_string(path)? == merged, "version already used");
            }
            Err(e) => return Err(e.into()),
        }
        Ok(merged.into())
    }
}
