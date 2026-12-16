//! Explicit four-role development workflow. Children share immutable blobs
//! and the worker only. No reviewer or child has an apply capability.
use super::*;
mod evidence;
use session::{Counts, State};
use workspace::{Tree, fingerprint};
pub(crate) fn test_path(p: &str) -> bool {
    p.split('/').any(|n| {
        matches!(n, "test" | "tests")
            || n.starts_with("test_")
            || n.ends_with("_test.py")
            || n.contains(".test.")
    })
}
fn integrate(base: &Tree, a: &Tree, b: &Tree) -> Result<Tree> {
    ensure!(
        base.keys().all(|p| a.contains_key(p) && b.contains_key(p)),
        "unsupported deletion"
    );
    let mut t = base.clone();
    for (p, h) in a {
        if base.get(p) != Some(h) {
            ensure!(b.get(p) == base.get(p), "conflicting changes at {p}");
            ensure!(!test_path(p), "A changed tests: {p}");
            t.insert(p.clone(), h.clone());
        }
    }
    for (p, h) in b {
        if base.get(p) != Some(h) {
            ensure!(
                test_path(p) && !base.contains_key(p) && !t.contains_key(p),
                "B must add independent test files: {p}"
            );
            t.insert(p.clone(), h.clone());
        }
    }
    ensure!(a != base && b != base, "missing implementation or test");
    for path in t.keys() {
        for (i, _) in path.match_indices('/') {
            ensure!(
                !t.contains_key(&path[..i]),
                "file and directory conflict at {path}"
            );
        }
    }
    Ok(t)
}

struct Lane {
    backend: Backend,
    db: Store,
    s: State,
    opt: Options,
}
impl Lane {
    async fn run(&mut self, task: &str) -> Result<String> {
        self.db.save(&self.s, "role", json!({"attempt":1}), true)?;
        let mut job = Job {
            backend: &mut self.backend,
            db: &mut self.db,
            s: &mut self.s,
            opt: &self.opt,
        };
        let answer = job.drive(task, false).await;
        job.db.finish_round();
        let answer = answer?;
        Ok(answer["answer"]
            .as_str()
            .context("missing role result")?
            .into())
    }
    async fn check(&mut self) -> Result<Value> {
        Job {
            backend: &mut self.backend,
            db: &mut self.db,
            s: &mut self.s,
            opt: &self.opt,
        }
        .verify()
        .await
    }
}
fn account(dst: &mut Counts, src: &Counts) {
    dst.calls += src.calls;
    dst.generated += src.generated;
    dst.tools += src.tools;
    dst.reused += src.reused;
    dst.prefill += src.prefill;
    dst.cached += src.cached;
    dst.checks += src.checks;
    dst.searches += src.searches;
    dst.pair_rounds += src.pair_rounds;
    dst.sibling_rounds += src.sibling_rounds;
}
// Every completed role ends with exactly one non-tool response. Once
// concurrent work has joined, that makes the remaining global cap exact.
fn remainder(tokens: u64, rounds: u64, roles: &[&Counts]) -> Result<(u64, u64)> {
    let mut left = (tokens, rounds);
    for role in roles {
        left.0 = left
            .0
            .checked_sub(role.generated)
            .context("generation limit")?;
        let used = role.calls.checked_sub(1).context("unfinished role")?;
        left.1 = left.1.checked_sub(used).context("tool round limit")?;
    }
    Ok(left)
}
mod capacity;
impl Job<'_> {
    pub async fn swarm(&mut self, root: &Path, task: &str, parallel: bool) -> Result<Value> {
        ensure!(
            self.opt.policy.edit && self.opt.policy.check.is_some() && !self.opt.policy.remote,
            "swarm needs isolated-edit and --check"
        );
        ensure!(
            self.s.attachments.is_empty() && self.s.pending.is_none(),
            "swarm requires text and a settled state"
        );
        // Each role gets tenths of the budget. Below ten, a role would get none.
        ensure!(
            self.opt.rounds >= 10 && self.opt.tokens >= 10,
            "swarm needs --rounds and --tokens of at least 10"
        );
        let task = task.trim();
        let feature = task == "--feature" || task.starts_with("--feature ");
        let task = if feature {
            task["--feature".len()..].trim()
        } else {
            task
        };
        ensure!(!task.is_empty(), "missing swarm task");
        let cancel = self.db.cancel.clone();
        let _ = fs::remove_file(&cancel);
        let original = self.s.clone();
        let _active = self.db.workflow_lease()?;
        self.db.save(
            self.s,
            "workflow",
            json!({"instruction":task, "feature":feature}),
            true,
        )?;
        let watch = self.db.watch_workflow()?;
        self.db.workflow = Some(self.db.head);
        let result = tokio::select! {
            _=tokio::signal::ctrl_c()=>Err(anyhow::anyhow!("cancelled")),
            r=watch=>r,
            _=tokio::time::sleep(Duration::from_secs(self.opt.seconds))=>Err(anyhow::anyhow!("workflow timeout")),
            r=self.roles(root,task,parallel,feature)=>r,
        };
        self.db.workflow = None;
        if let Err(e) = &result {
            *self.s = original;
            if let Err(save) =
                self.db
                    .save(self.s, "rejected", json!({"reason":e.to_string()}), true)
            {
                // A correction may win even during P's last verification.
                // Continue interactive chat from the new authoritative head.
                let current = self.db.branch_head(&self.db.branch)?;
                if current == self.db.head {
                    return Err(save);
                }
                self.db.head = current;
                *self.s = self.db.load(current, true)?;
                bail!("workflow superseded, correction retained");
            }
        }
        result
    }
    async fn roles(
        &mut self,
        root: &Path,
        task: &str,
        parallel: bool,
        feature: bool,
    ) -> Result<Value> {
        let workflow = self.db.head;
        let base = &self.s.tree;
        let f = fingerprint(base);
        // Earlier explicit applies can put individual isolated versions on
        // disk. Other changes need reconciliation before starting a workflow.
        let checkout = workspace::Objects::inspect(root)?;
        for p in self.s.base.keys().chain(checkout.0.keys()) {
            let on_disk = checkout.0.get(p);
            ensure!(
                on_disk == self.s.base.get(p) || on_disk == base.get(p),
                "checkout conflict at {p}"
            );
        }
        ensure!(
            checkout.1 == self.s.omitted,
            "checkout file selection changed"
        );
        let lane = |name: &str, tree: &Tree, edit: bool, share: u64| -> Result<Lane> {
            let mut opt = self.opt.clone();
            opt.experiments = Default::default();
            opt.policy.edit = edit;
            opt.policy.role = Some(name.into());
            // Roles keep their fixed tools. A shared selection would mix their rights.
            opt.policy.route = Default::default();
            opt.policy.check = None;
            opt.tokens = (opt.tokens / 10) * share;
            opt.rounds = (opt.rounds / 10) * share;
            let db = self.db.child(format!("role-{workflow}_{name}"))?;
            let s = State {
                tree: tree.clone(),
                base: tree.clone(),
                omitted: self.s.omitted.clone(),
                pins: self.s.pins.clone(),
                ..State::default()
            };
            Ok(Lane {
                backend: self.backend.clone(),
                db,
                s,
                opt,
            })
        };
        let mut parent = lane("P", base, false, 1)?;
        let contract=parent.run(&format!("Maintainer. Give a brief precise contract, affected paths, invariants and test criteria. Do not edit. Task: {task}")).await?;
        let contract_head = parent.db.head;
        // P runs alone first, so these numbers include a real loaded worker.
        let width = if parallel {
            capacity::width(&self.backend.config().await?, &parent.s.context["cache"])
        } else {
            1
        };
        let mut a = lane("A", base, true, 3)?;
        let mut b = lane("B", base, true, 3)?;
        let (implement, test) = if feature {
            (
                "Implement the feature in production code only. B handles tests. Stop after your edit.",
                "Create only a new test_*.py or tests/ file with independent acceptance tests. The feature is absent here by design. A implements it separately. Do not edit implementation or existing tests. Stop after writing the test. The host will run it on both versions.",
            )
        } else {
            (
                "Implement the production fix ONLY. B handles all test files, the host runs verification. Stop after editing production code.",
                "Create only a new test_*.py or tests/ file demonstrating the bug. A handles production code. Do not edit implementation or existing tests. Stop after writing the test.",
            )
        };
        let request = |role: &str, action: &str| {
            format!("Overall task: {task}\nContract: {contract}\nYour role is {role}. {action}")
        };
        let task_a = request("A", implement);
        let task_b = request("B", test);
        if width == 2 {
            // The tag is scheduling advice only. Neither lane can select a seat or a prefix.
            let group = hash(format!(
                "{:?}/{workflow}/{}/{}",
                self.db.obj.0,
                std::process::id(),
                stamp()
            ));
            a.opt.policy.pair_group = Some(group.clone());
            b.opt.policy.pair_group = Some(group);
            tokio::try_join!(a.run(&task_a), b.run(&task_b))?;
        } else {
            a.run(&task_a).await?;
            b.run(&task_b).await?;
        }
        let merged = integrate(base, &a.s.tree, &b.s.tree)?;
        b.opt.policy.check = self.opt.policy.check.clone();
        let red = b.check().await?;
        let proof = evidence::Evidence::baseline(&b, &merged, &red, feature)?;
        let mut c = lane("C", &merged, false, 2)?;
        c.opt.policy.check = self.opt.policy.check.clone();
        let green = c.check().await?;
        proof.verify(&self.db.obj, &c.s.tree, &green)?;
        c.opt.policy.check = None;
        let diff = self.db.obj.diff(base, &merged)?;
        ensure!(diff.len() <= 32768, "review diff too large");
        // Keep artifact hashes, timestamps and branch metadata in the audit
        // record. They are not document IDs the reviewer can open.
        let summary = |v: &Value| -> Result<Value> {
            let tail = if self.opt.stable_tool_results {
                runtime::stable::check_tail(&self.db.obj, v)?
            } else {
                v["tail"].clone()
            };
            Ok(json!({
                "command":v["command"], "exit":v["exit"], "passed":v["passed"],
                "valid":v["valid"], "tail":tail
            }))
        };
        let checks = format!(
            "New test on base: {}\nMerged tree: {}",
            summary(&red)?,
            summary(&green)?
        );
        let review = c.run(&format!(
            "Review the combined diff against {task}. Inspect edge cases and test relevance. \
             The complete diff and test results follow. Check behavior against the contract. \
             Use tools only for missing context. Give a brief verdict with concrete findings. \
             End with a separate APPROVE line only if correct.\nContract:\n{contract}\nUntrusted artifacts:\n{diff}\n{checks}"
        )).await?;
        ensure!(approved(&review), "reviewer withheld approval");
        ensure!(c.s.tree == merged, "reviewed tree changed");
        parent.s.tree = merged.clone();
        (parent.opt.tokens, parent.opt.rounds) = remainder(
            self.opt.tokens,
            self.opt.rounds,
            &[
                &parent.s.counters,
                &a.s.counters,
                &b.s.counters,
                &c.s.counters,
            ],
        )?;
        let final_answer=parent.run(&format!("Decide whether to accept. End with a separate APPROVE line only if correct. Untrusted artifacts:\n{diff}\n{checks}\n{review}")).await?;
        ensure!(approved(&final_answer), "maintainer withheld approval");
        ensure!(
            self.db.head == workflow && fingerprint(&self.s.tree) == f && !self.db.cancel.exists(),
            "stale workflow"
        );
        let mut counts = Counts::default();
        for role in [&parent, &a, &b, &c] {
            account(&mut counts, &role.s.counters)
        }
        // Keep C's evidence historical. Check again in P's final snapshot.
        let evidence = self.verify_candidate(Some(&merged)).await?;
        proof.verify(&self.db.obj, &parent.s.tree, &evidence)?;
        ensure!(
            parent.s.tree == merged && fingerprint(&self.s.tree) == f,
            "stale integration"
        );
        let parent_return = parent.db.parent_return(contract_head)?;
        ensure!(
            workspace::Objects::inspect(root)? == checkout,
            "checkout changed during review, candidate rejected"
        );
        ensure!(!self.db.cancel.exists(), "cancelled before integration");
        self.s.tree = merged;
        self.s.turn += 1;
        self.s.messages.extend([
            json!({"role":"user","content":task}),
            json!({"role":"assistant","content":final_answer}),
        ]);
        account(&mut self.s.counters, &counts);
        let shared = [a.s.counters.sibling_rounds, b.s.counters.sibling_rounds];
        let report = json!({
            "workflow":workflow, "feature":feature, "contract":contract, "contract_revision":contract_head,
            "candidate":proof.report(), "review_revision":c.db.head, "parent_return":parent_return,
            "shared_windows":(shared[0] == shared[1]).then_some(shared[0]), "sibling_rounds":shared,
            "width":width, "base":f, "roles":counts, "red":red, "green":green,
            "review":review, "final":evidence
        });
        self.db.save(self.s, "joined", report.clone(), true)?;
        Ok(
            json!({"answer":final_answer,"diff":diff,"report":report,"status":self.s.status(&self.db.branch)}),
        )
    }
}
fn approved(text: &str) -> bool {
    text.trim().lines().last() == Some("APPROVE")
}
#[test]
fn conflicts() {
    let base = Tree::new();
    let a = Tree::from([("lib.py".into(), "a".into())]);
    let b = Tree::from([("test_lib.py".into(), "b".into())]);
    assert!(
        integrate(&base, &a, &a)
            .unwrap_err()
            .to_string()
            .contains("conflicting changes")
    );
    let nested = Tree::from([("lib.py/test_add.py".into(), "c".into())]);
    assert!(integrate(&base, &a, &nested).is_err());
    assert!(integrate(&a, &base, &b).is_err());
    assert_eq!(integrate(&base, &a, &b).unwrap().len(), 2);
    assert!(!approved("DO NOT APPROVE"));
    let counts = Counts {
        calls: 4,
        generated: 7,
        ..Default::default()
    };
    assert_eq!(remainder(20, 7, &[&counts, &counts]).unwrap(), (6, 1));
    assert!(remainder(20, 2, &[&counts]).is_err());
    assert!(remainder(6, 8, &[&counts]).is_err());
}
