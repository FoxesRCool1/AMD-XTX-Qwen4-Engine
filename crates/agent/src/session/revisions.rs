use super::*;

#[derive(PartialEq, Eq)]
pub enum Projection {
    Current,
    Index,
    // These commands must work even when the current snapshot is damaged.
    History,
    Collection,
    Preview,
}

impl Projection {
    pub fn for_command(command: &str, task: &str, status_only: bool, apply: bool) -> Result<Self> {
        Ok(if status_only {
            Self::Index
        } else if command == "gc" {
            ensure!(task.is_empty(), "gc [--keep N] [--apply]");
            if apply {
                Self::Collection
            } else {
                Self::Preview
            }
        } else if matches!(command, "tree" | "restore" | "switch")
            || (command == "recall" && task.parse::<i64>().is_ok())
        {
            Self::History
        } else {
            Self::Current
        })
    }
}

impl Store {
    pub fn apply(&mut self, s: &mut State, root: &Path, arg: &str) -> Result<Value> {
        self.apply_against(s, root, arg, &s.base.clone())
    }

    /// The TUI can also compare against the last version it published itself.
    /// The session baseline remains immutable for diff, undo and restore.
    pub(crate) fn apply_against(
        &mut self,
        s: &mut State,
        root: &Path,
        arg: &str,
        expected: &Tree,
    ) -> Result<Value> {
        ensure!(s.pending.is_none(), "resolve pending effects before apply");
        s.pending = Some(format!("apply-{arg}"));
        self.save(s, "apply_start", json!({"path":arg}), false)?;
        let result = self.obj.apply(root, expected, &s.tree, arg);
        s.pending = None;
        if let Err(e) = result {
            self.save(
                s,
                "apply_error",
                json!({"path":arg,"error":format!("{e:#}")}),
                false,
            )
            .with_context(|| format!("{e:#}. The session could not record this"))?;
            return Err(e);
        }
        self.save(s, "applied", json!({"path":arg}), true)
            .with_context(|| format!("{arg} was written, but the session could not record it"))?;
        Ok(json!({"applied":arg}))
    }
}

impl State {
    // Tool calls and their results are a single unit. An interrupted group
    // must never become a valid restore point via a pin or other command.
    pub(crate) fn validate_commit(&self) -> Result<()> {
        ensure!(
            self.pending.is_none(),
            "unresolved effect, inspect /status then use /restore last"
        );
        validate_messages(&self.messages)
    }
}

pub(crate) fn validate_messages(messages: &[Value]) -> Result<()> {
    let mut iter = messages.iter();
    while let Some(m) = iter.next() {
        ensure!(
            matches!(m["role"].as_str(), Some("assistant" | "user")),
            "unexpected message role"
        );
        if let Some(calls) = m.get("tool_calls") {
            ensure!(m["role"] == "assistant", "unexpected tool calls");
            for call in calls.as_array().context("invalid tool calls")? {
                let tool = iter.next().context("incomplete tool group")?;
                ensure!(
                    tool["role"] == "tool"
                        && call["id"].is_string()
                        && call["id"] == tool["tool_call_id"]
                        && call["function"]["name"].is_string()
                        && call["function"]["name"] == tool["name"],
                    "mismatched tool group"
                );
            }
        }
    }
    Ok(())
}

impl Store {
    pub fn restore(&mut self, arg: &str) -> Result<State> {
        let id = if arg == "last" {
            Self::settled_id(&self.db, self.head)?
        } else {
            arg.parse()?
        };
        let restored = self.workspace_revision(id)?;
        self.save(&restored, "restore", json!({"source":id}), true)?;
        Ok(restored)
    }

    fn workspace_revision(&self, id: i64) -> Result<State> {
        let mut restored = self.load(id, true)?;
        // Compare with the session's immutable origin, even when the current
        // projection is unreadable. A role branch has its own workspace.
        let (branch, baseline): (String, String) = self.db.query_row(
            "select branch,(select json_extract(data,'$.snapshot_id') from events
             where kind='snapshot' order by seq limit 1) from events where seq=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        ensure!(
            !branch.starts_with("role-") && fingerprint(&restored.base) == baseline,
            "different workspace"
        );
        self.verify_objects(&mut restored)?;
        Ok(restored)
    }

    /// Keep a link to the raw event parent for audit. The nearest completed
    /// ancestor can be many events away, even on a different branch.
    pub fn tree(&self) -> Result<Value> {
        let mut heads = std::collections::BTreeMap::<i64, Vec<(String, i64)>>::new();
        let mut query = self
            .db
            .prepare("select branch,head from heads order by branch")?;
        for row in query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (branch, head) = row?;
            heads
                .entry(Self::settled_id(&self.db, head)?)
                .or_default()
                .push((branch, head));
        }
        let mut q = self.db.prepare(
            "select e.seq,branch,parent,kind,created,stable,retired.seq is null,
             cast(json_extract(data,'$.source') as integer),json_extract(data,'$.snapshot_id'),
             json_extract(data,'$.recipe'),json_extract(data,'$.schema_version'),state
             from events e left join retired on e.seq=retired.seq order by e.seq",
        )?;
        let mut rows = q.query([])?;
        let mut completed = std::collections::HashMap::from([(0_i64, (0_i64, None))]);
        let mut tree = vec![];
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let parent: i64 = row.get(2)?;
            let (previous, first) = *completed.get(&parent).context("broken event ancestry")?;
            if !row.get::<_, bool>(5)? {
                completed.insert(id, (previous, first.or(Some(id))));
                continue;
            }
            completed.insert(id, (id, None));
            let kind: String = row.get(3)?;
            let mut parents: Vec<_> = (previous != 0).then_some(previous).into_iter().collect();
            if matches!(kind.as_str(), "merge" | "restore" | "pick") {
                let src = row.get::<_, i64>(7)?;
                if src != previous {
                    parents.push(src);
                }
            }
            let at = heads.remove(&id).unwrap_or_default();
            let names: Vec<_> = at
                .iter()
                .filter(|(_, h)| *h == id)
                .map(|(b, _)| b)
                .collect();
            let unfinished: Vec<_> = at
                .iter()
                .filter(|(_, h)| *h != id)
                .map(|(b, h)| json!({"branch":b,"head":h}))
                .collect();
            tree.push(json!({"id":id, "branch":row.get::<_,String>(1)?, "parent":parent,
                "parents":parents, "event_range":[first.unwrap_or(id),id],
                "kind":kind,"created":row.get::<_,i64>(4)?,
                "head":names.first(), "heads":names, "unfinished":unfinished,
                "retained":row.get::<_,bool>(6)?, "snapshot":row.get::<_,Option<String>>(8)?,
                "recipe":row.get::<_,Option<String>>(9)?, "schema_version":row.get::<_,Option<i64>>(10)?,
                "state":row.get::<_,String>(11)?}));
        }
        Ok(json!(tree))
    }
}

impl Store {
    /// Apply only the changes since the fork. A restore can remove an
    /// isolated addition. Never turn that absence into an implicit deletion.
    pub fn incoming(&self, target: &State, source: i64) -> Result<Tree> {
        ensure!(
            Self::settled_id(&self.db, self.head)? == self.head,
            "finish or restore the current turn first"
        );
        let from = self.workspace_revision(source)?;
        let fork: i64 = self.db.query_row(
            "with recursive
             a(id) as (select ?1 union all select parent from events join a on seq=a.id where parent>0),
             b(id) as (select ?2 union all select parent from events join b on seq=b.id where parent>0)
             select max(a.id) from a join b using(id)", [self.head,source], |r|r.get(0))?;
        let base = self.load(fork, true)?.tree;
        let mut merged = target.tree.clone();
        for path in base.keys() {
            ensure!(
                from.tree.contains_key(path),
                "cannot import deletion of {path}"
            );
        }
        for (path, id) in from.tree {
            if base.get(&path) == Some(&id) || merged.get(&path) == Some(&id) {
                continue;
            }
            ensure!(
                merged.get(&path) == base.get(&path),
                "conflicting edits to {path}"
            );
            merged.insert(path, id);
        }
        ensure!(merged != target.tree, "no incoming changes");
        Ok(merged)
    }
}

#[test]
fn incomplete_or_misordered_exchanges_are_not_commits() {
    let calls = json!({"role":"assistant","tool_calls":[
        {"id":"a","function":{"name":"read_range"}},
        {"id":"b","function":{"name":"search"}}]});
    let read = json!({"role":"tool","name":"read_range","tool_call_id":"a"});
    let search = json!({"role":"tool","name":"search","tool_call_id":"b"});
    let mut group = vec![calls, read, search];
    assert!(validate_messages(&group).is_ok());
    assert!(validate_messages(&group[1..]).is_err());
    assert!(validate_messages(&group[..2]).is_err());
    group.swap(1, 2);
    assert!(validate_messages(&group).is_err());
    group.swap(1, 2);
    group[2]["name"] = json!("apply_patch");
    assert!(validate_messages(&group).is_err());
}
