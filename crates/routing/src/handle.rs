//! K3: the model calls a tool it found through a fixed `invoke_tool` and a handle.
//! A handle is an index into this process' table. Text in the history is worth nothing:
//! a string that is not in the table, or no longer matches, is refused.
use crate::{Entry, sha};
use anyhow::{Context, Result, ensure};
use std::collections::HashMap;

/// A handle works in the turn that issued it and the one after.
pub const TURNS: u64 = 2;

struct Issued {
    id: String,
    contract: String,
    policy: u64,
    scope: String,
    turn: u64,
}

#[derive(Default)]
pub struct Handles(HashMap<String, Issued>);

impl Handles {
    /// Same contract and policy give the same text, so repeated prompts stay identical.
    /// `scope` is session and branch. It is checked, but not part of the text.
    pub fn issue(&mut self, e: &Entry, policy: u64, scope: &str, turn: u64) -> String {
        let text = format!(
            "t_{}",
            &sha(format!("{}:{}:{policy}", e.id(), e.hash))[..10]
        );
        self.0.insert(
            text.clone(),
            Issued {
                id: e.id(),
                contract: e.hash.clone(),
                policy,
                scope: scope.into(),
                turn,
            },
        );
        text
    }
    /// The tool's ID. The caller still checks the contract and the rights of that tool.
    pub fn resolve(
        &self,
        handle: &str,
        current: impl Fn(&str) -> Option<String>,
        policy: u64,
        scope: &str,
        turn: u64,
    ) -> Result<String> {
        let h = self
            .0
            .get(handle)
            .context("unknown handle, call tool_search first")?;
        ensure!(h.scope == scope, "handle belongs to another session");
        ensure!(
            h.policy == policy && turn >= h.turn && turn < h.turn + TURNS,
            "handle expired, call tool_search again"
        );
        ensure!(
            current(&h.id).as_ref() == Some(&h.contract),
            "tool changed, call tool_search again"
        );
        Ok(h.id.clone())
    }
    /// Handle and tool ID of everything `resolve` would still accept here.
    pub fn open(&self, policy: u64, scope: &str, turn: u64) -> Vec<(&str, &str)> {
        let mut list: Vec<_> = self
            .0
            .iter()
            .filter(|(_, h)| {
                h.scope == scope && h.policy == policy && turn >= h.turn && turn < h.turn + TURNS
            })
            .map(|(text, h)| (text.as_str(), h.id.as_str()))
            .collect();
        list.sort_unstable_by_key(|(_, id)| *id);
        list
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[test]
fn handles_expire_and_never_cross_sessions() {
    let e = serde_json::from_value::<Entry>(serde_json::json!({"name":"go","description":"",
        "effects":["read"],"parameters":{"type":"object"}}))
    .unwrap()
    .seal("demo", true)
    .unwrap();
    let mut h = Handles::default();
    let now = |_: &str| Some(e.hash.clone());
    let key = h.issue(&e, 1, "s1/main", 5);
    assert_eq!(h.issue(&e, 1, "s1/main", 5), key);
    assert_eq!(h.resolve(&key, now, 1, "s1/main", 6).unwrap(), "demo/go");
    assert_eq!(h.open(1, "s1/main", 6), [(key.as_str(), "demo/go")]);
    for (policy, scope, turn) in [(2, "s1/main", 5), (1, "s2/main", 5), (1, "s1/main", 7)] {
        assert!(h.resolve(&key, now, policy, scope, turn).is_err());
        assert!(h.open(policy, scope, turn).is_empty());
    }
    assert!(
        h.resolve(&key, |_| Some("new".into()), 1, "s1/main", 5)
            .is_err()
    );
    assert!(h.resolve(&key, |_| None, 1, "s1/main", 5).is_err());
    assert!(h.resolve("t_0000000000", now, 1, "s1/main", 5).is_err());
    assert!(
        Handles::default()
            .resolve(&key, now, 1, "s1/main", 5)
            .is_err()
    );
}
