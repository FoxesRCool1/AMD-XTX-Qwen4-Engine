//! Tie the review to the exact candidate and check the new Python test
//! actually ran. A failure in some other module is not a reproducer.
use super::*;
use std::collections::BTreeSet;

pub(super) struct Evidence {
    scope: String,
    candidate: String,
    modules: BTreeSet<String>,
    reproduced: BTreeSet<String>,
}

fn valid(v: &Value, scope: &str, snapshot: &str) -> Result<()> {
    ensure!(
        v["valid"] == true
            && v["scope"] == scope
            && v["snapshot"] == snapshot
            && v["command"] == json!(check::argv(scope)?)
            && v["environment"] == "bwrap-v1 /work"
            && v["exit"]
                .as_i64()
                .is_some_and(|code| (0..=125).contains(&code)),
        "invalid or stale {scope} evidence"
    );
    Ok(())
}

// unittest -v prints the ID followed by a status, sometimes on a second
// line after a docstring. Exclude skips, expected failures and loader errors.
fn cases(log: &str, modules: &BTreeSet<String>, passed: bool) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut lines = log.lines();
    while let Some(line) = lines.next() {
        let Some((method, rest)) = line.split_once(" (") else {
            continue;
        };
        let Some((name, suffix)) = rest.split_once(')') else {
            continue;
        };
        let Some((class, suffix_method)) = name.rsplit_once('.') else {
            continue;
        };
        let Some((module, _)) = class.rsplit_once('.') else {
            continue;
        };
        if !modules.contains(module) || method != suffix_method {
            continue;
        }
        let status = if suffix.is_empty() {
            lines.next().unwrap_or_default()
        } else {
            suffix
        };
        if matches!(
            (passed, status.rsplit_once("... ").map(|(_, v)| v)),
            (true, Some("ok")) | (false, Some("FAIL" | "ERROR"))
        ) {
            found.insert(name.to_owned());
        }
    }
    found
}

impl Evidence {
    pub(super) fn baseline(b: &Lane, merged: &Tree, red: &Value, feature: bool) -> Result<Self> {
        let scope = b.opt.policy.check.as_deref().context("missing scope")?;
        valid(red, scope, &fingerprint(&b.s.tree))?;
        let modules: BTreeSet<_> =
            b.s.tree
                .keys()
                .filter(|p| !b.s.base.contains_key(*p))
                .filter_map(|p| p.strip_suffix(".py"))
                .map(|p| p.replace('/', "."))
                .collect();
        let mut reproduced = BTreeSet::new();
        if !feature {
            ensure!(
                red["passed"] == false && red["exit"] != 0,
                "test did not reproduce"
            );
            if scope == "python" {
                let log =
                    b.db.obj
                        .text(red["artifact"].as_str().context("missing test output")?)?;
                reproduced = cases(&log, &modules, false);
                ensure!(!reproduced.is_empty(), "no failing case in B's new tests");
            }
        }
        Ok(Self {
            scope: scope.to_owned(),
            candidate: fingerprint(merged),
            modules,
            reproduced,
        })
    }

    pub(super) fn verify(&self, obj: &workspace::Objects, tree: &Tree, v: &Value) -> Result<()> {
        ensure!(
            fingerprint(tree) == self.candidate,
            "candidate changed after review"
        );
        valid(v, &self.scope, &self.candidate)?;
        ensure!(
            v["passed"] == true && v["exit"] == 0,
            "candidate check failed"
        );
        if self.scope == "python" {
            let log = obj.text(v["artifact"].as_str().context("missing test output")?)?;
            let passed = cases(&log, &self.modules, true);
            ensure!(
                !passed.is_empty() && self.reproduced.is_subset(&passed),
                "B's tests missing, skipped or failing on candidate"
            );
        }
        Ok(())
    }

    pub(super) fn report(&self) -> Value {
        json!({"snapshot":self.candidate,"scope":self.scope,"reproduced":self.reproduced})
    }
}

#[test]
fn discovery_checks_named_failures_and_exact_candidates() {
    let modules = BTreeSet::from(["test_calc".into()]);
    let log = "test_one (test_calc.C.test_one)\nDoc. ... FAIL\ntest_two (test_calc.C.test_two) ... ok\ntest_three (test_calc.C.test_three) ... skipped 'disabled'\ntest_old (test_calc_more.C.test_old) ... ERROR";
    assert_eq!(
        cases(log, &modules, false),
        BTreeSet::from(["test_calc.C.test_one".into()])
    );
    assert_eq!(
        cases(log, &modules, true),
        BTreeSet::from(["test_calc.C.test_two".into()])
    );
    let v = json!({"snapshot":"checked","scope":"python","command":check::argv("python").unwrap(),
        "valid":true,"exit":0,"environment":"bwrap-v1 /work"});
    valid(&v, "python", "checked").unwrap();
    assert!(valid(&v, "python", "edited").is_err());
    assert!(valid(&v, "node", "checked").is_err());
}
