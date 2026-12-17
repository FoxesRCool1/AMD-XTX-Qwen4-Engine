//! A positive index entry is a hint. Recheck the underlying immutable
//! revision, check output and workspace before confirming it to the user.
use super::*;

impl Store {
    pub(crate) fn check_started(&self, id: &str) -> Result<bool> {
        // Tool IDs come from the backend. Only the recorded operation can
        // establish that an interrupted effect was a local check.
        Ok(self.db.query_row(
            "select exists(select 1 from events where seq=? and coalesce(json_extract(data,'$.call_id'),json_extract(data,'$.id'))=?
             and (kind='check_start' or (kind='tool_start' and json_extract(data,'$.name')='run_check')))",
            params![self.head, id], |row| row.get(0))?)
    }

    pub(crate) fn git_head(&self) -> Option<String> {
        let path = self.root.join(".git");
        if !path.exists() {
            return Some("none".into());
        }
        let dir = if path.is_file() {
            let text = fs::read_to_string(path).ok()?;
            self.root.join(text.strip_prefix("gitdir: ")?.trim())
        } else {
            path
        };
        // HEAD alone usually contains a branch name. Bind proof to both
        // the branch and its resolved commit, including packed refs.
        let mut head = fs::read(dir.join("HEAD")).ok()?;
        let commit = workspace::git(&self.root)
            .args(["rev-parse", "--verify", "HEAD"])
            .output()
            .ok()?;
        if !commit.status.success() {
            return None;
        }
        head.extend(commit.stdout);
        Some(hash(head))
    }

    pub(crate) fn status(&self, state: &State) -> Value {
        self.status_during(state, None)
    }
    /// `own` is the read-only call that asks. Its own record is not an open effect.
    /// Any other pending call still leaves the state unverified.
    pub(crate) fn status_during(&self, state: &State, own: Option<&str>) -> Value {
        let settle = |s: &State| {
            let mut s = s.clone();
            s.pending = None;
            s
        };
        let asks = |s: &State| own.is_some() && s.pending.as_deref() == own;
        let settled;
        let state = if asks(state) {
            settled = settle(state);
            &settled
        } else {
            state
        };
        let mut report = state.status(&self.branch);
        if report["current"] != true {
            if !report["check"].is_null() {
                report["historical"] = json!(true);
            }
            return report;
        }
        let check = &report["check"];
        let valid = || -> Option<()> {
            let mut reader = pack::Reader::new(&self.db, &self.obj)
                .ok()?
                .with_workspace(state);
            let mut actual = self.load_parts(&mut reader, self.head, false).ok()?;
            if asks(&actual) {
                actual = settle(&actual);
            }
            let saved = actual.status(&self.branch);
            if saved["current"] != true
                || saved["check"] != *check
                || check["git_head"] != self.git_head()?
                || self.branch_head(&self.branch).ok()? != self.head
            {
                return None;
            }
            self.obj.get(check["artifact"].as_str()?).ok()?;
            if actual.omitted.is_empty() && self.staging.exact_live(&self.root, &actual.tree) {
                return Some(());
            }
            let (live, omitted) = Objects::inspect(&self.root).ok()?;
            if (live != actual.base && live != actual.tree) || omitted != actual.omitted {
                return None;
            }
            Some(())
        };
        if valid().is_none() {
            report["historical"] = json!(true);
            report["current"] = json!(false);
            report["result"] = json!("unverified");
        }
        report
    }
}
