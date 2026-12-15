//! Session management and inverse edits on the isolated object tree.
use super::*;

impl Store {
    pub fn session_name(&self) -> &str {
        &self.id[65..]
    }
    fn project(&self) -> &Path {
        self.obj.0.parent().unwrap().parent().unwrap()
    }
    pub fn sessions(&self, filter: &str) -> Result<Value> {
        let mut rows = vec![];
        for item in fs::read_dir(self.project())? {
            let item = item?;
            let key = item.file_name().to_string_lossy().into_owned();
            if name(&key).is_err() || !item.file_type()?.is_dir() {
                continue;
            }
            let file = item.path().join("history.sqlite");
            if !file.symlink_metadata().is_ok_and(|m| m.is_file()) {
                continue;
            }
            let Ok(db) =
                Connection::open_with_flags(file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            else {
                continue;
            };
            let Ok((branch,head,time))=db.query_row("select active.branch,head,created from active join heads using(branch) join events on events.seq=head",[],|row|Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?,row.get::<_,i64>(2)?)))else{continue};
            let title:String=db.query_row("select json_extract(data,'$.title') from events where kind='rename' order by seq desc limit 1",[],|r|r.get(0)).unwrap_or_default();
            if key.contains(filter) || branch.contains(filter) || title.contains(filter) {
                rows.push(
                    json!({"name":key,"title":title,"branch":branch,"head":head,"last_ms":time}),
                )
            }
        }
        rows.sort_by_key(|r| std::cmp::Reverse(r["last_ms"].as_i64()));
        Ok(json!({"sessions":rows,"active":self.session_name()}))
    }
    pub fn open_session(&self, key: &str, new: bool) -> Result<(Store, State)> {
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
        Store::open(&self.root, key, true, Projection::Current, None)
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
