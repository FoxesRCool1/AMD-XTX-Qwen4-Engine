//! Registered, allowed, findable, visible and executable are five different things.
//! This file covers the first three. A snapshot never changes after a request used it.
use crate::{Effect, Entry, sha};
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Default)]
pub struct Registry {
    rev: u64,
    entries: BTreeMap<String, Arc<Entry>>,
    current: Option<Arc<Snapshot>>,
}

/// What one namespace update did. Removed and changed tools lose their handles.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Change {
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}
impl Change {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

pub struct Snapshot {
    pub rev: u64,
    pub hash: String,
    pub entries: BTreeMap<String, Arc<Entry>>,
    aliases: BTreeMap<String, String>,
}
impl Snapshot {
    pub fn get(&self, id: &str) -> Option<&Arc<Entry>> {
        self.entries.get(id)
    }
    /// Exact alias only. A near miss is an error for the model, never a correction.
    pub fn by_alias(&self, alias: &str) -> Option<&Arc<Entry>> {
        self.entries.get(self.aliases.get(alias)?)
    }
}

impl Registry {
    /// Replace everything a source offers in one step, or nothing at all.
    pub fn replace(&mut self, namespace: &str, tools: Vec<Entry>) -> Result<Change> {
        let mut next = self.entries.clone();
        next.retain(|_, e| e.namespace != namespace);
        for tool in tools {
            ensure!(
                tool.namespace == namespace && !tool.hash.is_empty(),
                "unsealed tool"
            );
            let id = tool.id();
            ensure!(
                next.insert(id.clone(), Arc::new(tool)).is_none(),
                "duplicate tool {id}"
            );
        }
        let aliases = aliases(&next)?;
        let mut change = Change::default();
        for (id, e) in &next {
            match self.entries.get(id) {
                None => change.added.push(id.clone()),
                Some(old) if old.hash != e.hash => change.changed.push(id.clone()),
                Some(_) => {}
            }
        }
        change.removed = self
            .entries
            .keys()
            .filter(|id| !next.contains_key(*id))
            .cloned()
            .collect();
        if change.is_empty() && self.current.is_some() {
            return Ok(change);
        }
        self.rev += 1;
        let digest: Vec<_> = next.iter().map(|(id, e)| (id, &e.hash)).collect();
        self.current = Some(Arc::new(Snapshot {
            rev: self.rev,
            hash: sha(serde_json::to_vec(&digest)?),
            entries: next.clone(),
            aliases,
        }));
        self.entries = next;
        Ok(change)
    }
    pub fn snapshot(&mut self) -> Arc<Snapshot> {
        self.current
            .get_or_insert_with(|| {
                Arc::new(Snapshot {
                    rev: 0,
                    hash: sha("[]"),
                    entries: BTreeMap::new(),
                    aliases: BTreeMap::new(),
                })
            })
            .clone()
    }
}

fn aliases(entries: &BTreeMap<String, Arc<Entry>>) -> Result<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    for (id, e) in entries {
        if let Some(old) = map.insert(e.alias(), id.clone()) {
            anyhow::bail!("alias collision between {old} and {id}");
        }
    }
    Ok(map)
}

/// The rights of this session at this moment. Build it fresh before each use.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Access {
    pub capabilities: BTreeSet<String>,
    pub role: Option<String>,
    pub offline: bool,
    /// Sources that are connected and trusted right now. Native tools need no entry.
    pub sources: BTreeSet<String>,
}
impl Access {
    pub fn check(&self, e: &Entry) -> Result<()> {
        match &self.role {
            None => {}
            Some(role) => ensure!(e.roles.contains(role), "not available to role {role}"),
        }
        ensure!(
            e.native() || self.sources.contains(&e.namespace),
            "source {} is not active",
            e.namespace
        );
        ensure!(
            !self.offline || !e.effects.contains(&Effect::Network),
            "offline"
        );
        for need in &e.requires {
            self.capabilities
                .get(need)
                .with_context(|| format!("requires {need}"))?;
        }
        Ok(())
    }
    pub fn allowed(&self, e: &Entry) -> bool {
        self.check(e).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(ns: &str, name: &str, desc: &str) -> Entry {
        serde_json::from_value::<Entry>(json!({"name":name,"description":desc,
            "effects":["read"],"parameters":{"type":"object","properties":{}}}))
        .unwrap()
        .seal(ns, true)
        .unwrap()
    }

    #[test]
    fn updates_are_atomic_and_old_snapshots_stay_valid() {
        let mut r = Registry::default();
        r.replace("native", vec![tool("native", "search", "a")])
            .unwrap();
        let change = r
            .replace("a", vec![tool("a", "search", "x"), tool("a", "list", "y")])
            .unwrap();
        assert_eq!(change.added, ["a/list", "a/search"]);
        let old = r.snapshot();
        // The same name from another source never displaces the native tool.
        assert_eq!(old.by_alias("search").unwrap().namespace, "native");
        assert_eq!(old.by_alias("a__search").unwrap().namespace, "a");
        assert!(
            r.replace("a", vec![tool("a", "new", "x"), tool("a", "new", "x")])
                .is_err()
        );
        assert_eq!(r.snapshot().rev, old.rev);
        let change = r
            .replace("a", vec![tool("a", "search", "changed")])
            .unwrap();
        assert_eq!(change.changed, ["a/search"]);
        assert_eq!(change.removed, ["a/list"]);
        assert!(old.get("a/list").is_some() && r.snapshot().get("a/list").is_none());
        assert_ne!(old.hash, r.snapshot().hash);
        let rev = r.snapshot().rev;
        assert!(
            r.replace("a", vec![tool("a", "search", "changed")])
                .unwrap()
                .is_empty()
        );
        assert_eq!(r.snapshot().rev, rev);
    }

    #[test]
    fn different_sources_cannot_share_an_alias() {
        let mut r = Registry::default();
        r.replace("a__b", vec![tool("a__b", "c", "")]).unwrap();
        assert!(r.replace("a", vec![tool("a", "b__c", "")]).is_err());
        assert!(r.snapshot().get("a/b__c").is_none());
    }

    #[test]
    fn rights_depend_on_the_session_not_on_the_entry() {
        let mut e = tool("native", "apply_patch", "");
        e.requires = vec!["edit".into()];
        let mut a = Access::default();
        assert!(!a.allowed(&e));
        a.capabilities.insert("edit".into());
        assert!(a.allowed(&e));
        a.role = Some("C".into());
        assert!(!a.allowed(&e));
        let mut m = tool("mcp.x", "go", "");
        m.effects = vec![Effect::Network];
        let mut a = Access::default();
        assert!(!a.allowed(&m));
        a.sources.insert("mcp.x".into());
        assert!(a.allowed(&m));
        a.offline = true;
        assert!(!a.allowed(&m));
    }
}
