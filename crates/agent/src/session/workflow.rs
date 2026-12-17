//! Only a correction addressed to the exact active workflow may advance
//! the parent head while its writer is busy. The same SQL compare-and-swap
//! publishes the correction and the join, so only one of them can win.
use super::*;
use rusqlite::{Transaction, TransactionBehavior};

impl Store {
    pub fn save(&mut self, s: &State, kind: &str, data: Value, stable: bool) -> Result<()> {
        ensure!(self._lock.is_some(), "read-only session");
        let start = Instant::now();
        let saved = self
            .db
            .unchecked_transaction()
            .map_err(Into::into)
            .and_then(|tx| self.append(tx, s, kind, data, stable));
        self.head = saved.with_context(|| {
            format!("cannot save the session in {}", self.directory().display())
        })?;
        self.timing.store += start.elapsed();
        Ok(())
    }

    fn append(
        &self,
        tx: Transaction<'_>,
        s: &State,
        kind: &str,
        data: Value,
        stable: bool,
    ) -> Result<i64> {
        let (next, prefix) = self.insert(&tx, self.head, s, kind, data, stable)?;
        tx.commit()?;
        self.cursor.replace(prefix);
        Ok(next)
    }

    /// Archive and replacement are one publication. A failing second
    /// write must not move either the stored or the in-memory head.
    pub(crate) fn save_compaction(
        &mut self,
        old: &State,
        next: &mut State,
        stable: bool,
        describe: impl FnOnce(i64, &mut State) -> Value,
    ) -> Result<()> {
        ensure!(self._lock.is_some(), "read-only session");
        ensure!(
            old.book.revision == next.book.revision,
            "stale pin revision"
        );
        let start = Instant::now();
        let tx = self.db.unchecked_transaction()?;
        let (archive, _) = self.insert(&tx, self.head, old, "before_compact", Value::Null, true)?;
        let info = describe(archive, next);
        let (head, prefix) = self.insert(&tx, archive, next, "compact", info, stable)?;
        tx.commit()?;
        self.cursor.replace(prefix);
        self.head = head;
        self.timing.store += start.elapsed();
        Ok(())
    }

    fn insert(
        &self,
        tx: &Transaction<'_>,
        parent: i64,
        s: &State,
        kind: &str,
        mut data: Value,
        stable: bool,
    ) -> Result<(i64, Option<parts::Prefix>)> {
        if stable {
            s.validate_commit()?;
        }
        let (state, prefix) = parts::write(tx, &self.obj, s, &self.cursor)?;
        // Objects::put publishes through artifact::publish, which syncs
        // both the file and its directory before returning on Linux.
        if let Some((job, revision)) = live::position() {
            data["job"] = json!(job);
            data["plan_revision"] = json!(revision);
        }
        data["schema_version"] = json!(4);
        data["recipe"] = json!(hash(context::system(s)));
        data["snapshot_id"] = json!(fingerprint(&s.tree));
        data["turn_id"] = json!(s.turn);
        data["session_id"] = json!(self.id);
        tx.prepare_cached("insert into events(branch,parent,kind,data,state,stable,created) values(?,?,?,?,?,?,?)")?.execute(params![self.branch,parent,kind,data.to_string(),state,stable,stamp() as i64])?;
        let next = tx.last_insert_rowid();
        portable::append(tx, next, s, &data)?;
        // Publish only over the head we loaded. If another writer advanced
        // it, the new event and report roll back together.
        let moved = tx
            .prepare_cached(
                "insert into heads values(?,?) on conflict(branch) do update
             set head=excluded.head where heads.head=?",
            )?
            .execute(params![self.branch, next, parent])?;
        ensure!(moved == 1, "stale session, reload the branch");
        let mut report = s.status(&self.branch);
        if kind == "workflow" {
            report["workflow"] = json!(next);
        } else if matches!(kind, "check_start" | "check_end")
            && let Some(id) = self.workflow
        {
            report["workflow"] = json!(id);
        }
        if !stable {
            report["last_completed"] = json!(Self::settled_id(tx, parent)?);
        }
        tx.prepare_cached("insert or replace into reports values(?,?,?)")?
            .execute(params![self.branch, next, report.to_string()])?;
        Ok((next, prefix))
    }

    pub fn cancel(&self) -> Result<Value> {
        fs::write(&self.cancel, "cancel")?;
        Ok(json!({"requested":true}))
    }

    // A chat can own the session writer long after an interrupted workflow.
    // Only the live coordinator holds this shorter lease.
    pub(crate) fn workflow_lease(&self) -> Result<File> {
        let file = File::options()
            .create(true)
            .write(true)
            .truncate(false)
            .open(self.obj.0.parent().unwrap().join("workflow.lock"))?;
        file.try_lock().context("workflow busy")?;
        Ok(file)
    }

    pub fn correct(&mut self, arg: &str) -> Result<Value> {
        let (id, text) = arg.split_once(' ').context("correct WORKFLOW TEXT")?;
        let id = id.parse::<i64>()?;
        let text = text.trim();
        ensure!(!text.is_empty() && text.len() <= 8192, "invalid correction");
        let writer = File::open(self.obj.0.parent().unwrap().join("workflow.lock"))
            .context("no running workflow")?;
        ensure!(
            matches!(writer.try_lock(), Err(fs::TryLockError::WouldBlock)),
            "no running workflow"
        );
        // Serialize with the final check and read the newest head, including
        // a possible in-flight check_start. Discard its provisional evidence.
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        self.head = tx.query_row(
            "select h.head from heads h join reports r on r.branch=h.branch and r.head=h.head
             join active a on a.branch=h.branch where h.branch=? and json_extract(r.summary,'$.workflow')=?",
            params![self.branch, id], |r| r.get(0)
        ).optional()?.context("stale workflow")?;
        let mut original = self.load(id, true)?;
        if !original.pins.iter().any(|p| p == text) {
            let next = tx.query_row("select max(seq)+1 from events", [], |r| r.get(0))?;
            original.edit_pin("/pin", text, next)?;
        }
        self.head = self.append(
            tx,
            &original,
            "correction",
            json!({"workflow":id, "value":text}),
            true,
        )?;
        Ok(json!({"corrected":id,"pins":original.pins,"status":original.status(&self.branch)}))
    }

    pub(crate) fn watch_workflow(&self) -> Result<impl Future<Output = Result<Value>> + use<>> {
        let db = Connection::open(self.db.path().context("missing path")?)?;
        let branch = self.branch.clone();
        let id = self.head;
        let cancel = self.cancel.clone();
        Ok(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(50)).await;
                ensure!(!cancel.exists(), "cancelled");
                let active: Option<i64> = db.query_row(
                    "select json_extract(summary,'$.workflow') from reports where branch=?",
                    [&branch],
                    |r| r.get(0),
                )?;
                ensure!(active == Some(id), "workflow superseded");
            }
        })
    }
}

impl Store {
    // Capture P's first completion after the other roles, before a tool
    // follow-up can replace a full replay with a cheap live hit in /context.
    pub(crate) fn parent_return(&self, after: i64) -> Result<Value> {
        let data: String = self.db.query_row(
            "select data from events where branch=? and seq>? and kind='reply' order by seq limit 1",
            params![self.branch,after], |r| r.get(0))?;
        let reply: Value = serde_json::from_str(&data)?;
        let mut state = State::default();
        context::observe(&mut state, &reply["usage"], &reply["timings"]);
        Ok(state.context["cache"].take())
    }
}
