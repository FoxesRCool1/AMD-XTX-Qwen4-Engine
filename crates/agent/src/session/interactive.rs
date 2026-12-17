//! Session management and inverse edits on the isolated object tree.
use super::*;

fn summary(db: &Connection) -> Result<(String, String, i64, i64)> {
    let (branch, head, time) = db.query_row(
        "select active.branch,head,created from active join heads using(branch) join events on events.seq=head",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let title = db
        .query_row(
            "select json_extract(data,'$.title') from events where kind='rename' order by seq desc limit 1",
            [],
            |r| r.get(0),
        )
        .unwrap_or_default();
    Ok((title, branch, head, time))
}

impl Store {
    /// Disk blocks of the closed and open files of this session.
    pub(crate) fn stored_bytes(&self) -> u64 {
        use std::os::unix::fs::MetadataExt;
        let dir = self.directory();
        [dir.to_owned(), dir.join("objects"), dir.join("read-cache")]
            .iter()
            .filter_map(|d| fs::read_dir(d).ok())
            .flat_map(|entries| entries.flatten())
            .filter_map(|e| e.metadata().ok())
            .filter(|m| m.is_file())
            .map(|m| m.blocks() * 512)
            .sum()
    }
    pub fn session_name(&self) -> &str {
        &self.id[65..]
    }
    pub(crate) fn directory(&self) -> &Path {
        self.obj.0.parent().unwrap()
    }
    fn project(&self) -> &Path {
        self.directory().parent().unwrap()
    }
    pub fn sessions(&self, filter: &str) -> Result<Value> {
        let mut rows = vec![];
        for item in fs::read_dir(self.project())? {
            let item = item?;
            let key = item.file_name().to_string_lossy().into_owned();
            if name(&key).is_err() || !item.file_type()?.is_dir() {
                continue;
            }
            // A session that cannot be read must not just disappear from the list.
            let (title, branch, head, time) = match schema::fresh(&item.path()) {
                Ok(true) => continue,
                Ok(false) => schema::look(&item.path().join("history.sqlite"), summary),
                Err(e) => Err(e),
            }
            .unwrap_or_else(|_| {
                (
                    "cannot be read, open it for details".into(),
                    String::new(),
                    0,
                    0,
                )
            });
            if key.contains(filter) || branch.contains(filter) || title.contains(filter) {
                rows.push(
                    json!({"name":key,"title":title,"branch":branch,"head":head,"last_ms":time}),
                )
            }
        }
        rows.sort_by_key(|r| std::cmp::Reverse(r["last_ms"].as_i64()));
        Ok(json!({"sessions":rows,"active":self.session_name()}))
    }
    pub fn open_session(&self, key: &str, new: bool, tell: Tell<'_>) -> Result<(Store, State)> {
        name(key)?;
        let dir = self.project().join(key);
        if new {
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&dir)
                .context("session exists")?;
        } else {
            ensure!(
                dir.canonicalize()? == dir && dir.join("history.sqlite").is_file(),
                "unknown session"
            );
        }
        Store::open(&self.root, key, true, Projection::Current, None, tell)
    }
    pub fn undo_edit(&mut self, s: &mut State, arg: &str) -> Result<Value> {
        s.validate_commit()?;
        let mut id = self.head;
        let (before, source) = loop {
            let (kind, parent): (String, i64) = self
                .db
                .query_row(
                    "select kind,parent from events where seq=? and branch=?",
                    params![id, self.branch],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .context("no reversible edit")?;
            ensure!(
                !matches!(
                    kind.as_str(),
                    "restore" | "undo_edit" | "applied" | "joined" | "pick"
                ),
                "no isolated edit since {kind}"
            );
            if kind == "before_tools" {
                let prior = self.load(id, true)?;
                if prior.tree != s.tree {
                    break (prior, id);
                }
            }
            ensure!(parent > 0, "no earlier edit");
            id = parent;
        };
        let changed = s
            .tree
            .iter()
            .filter(|(p, h)| before.tree.get(*p) != Some(*h))
            .map(|(p, _)| p.clone())
            .collect::<Vec<_>>();
        let key = format!("{source}@{}-{}", self.head, fingerprint(&s.tree));
        if arg.is_empty() {
            return Ok(
                json!({"preview":"undo isolated tool group","paths":changed,"forward_patch":self.obj.diff(&before.tree,&s.tree)?,"confirm":format!("/undo {key}")}),
            );
        }
        ensure!(arg == key, "stale edit, preview /undo again");
        let (live, _) = Objects::inspect(&self.root)?;
        for p in &changed {
            ensure!(live.get(p) == s.base.get(p), "checkout conflict at {p}");
            self.obj.get(&s.tree[p])?;
            if let Some(h) = before.tree.get(p) {
                self.obj.get(h)?;
            }
        }
        let mut next = s.clone();
        next.tree = before.tree;
        self.save(
            &next,
            "undo_edit",
            json!({"source":source,"paths":changed}),
            true,
        )?;
        *s = next;
        Ok(json!({"undone":changed,"checkout_written":false}))
    }
}
