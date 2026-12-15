//! A positive index entry is a hint. Recheck the underlying immutable
//! revision, check output and workspace before confirming it to the user.
use super::*;

impl Store {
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
        Some(hash(fs::read(dir.join("HEAD")).ok()?))
    }

    pub(crate) fn status(&self, state: &State) -> Value {
        let mut report = state.status(&self.branch);
        if report["current"] != true {
            return report;
        }
        let check = &report["check"];
        let valid = || -> Option<()> {
            let actual = self.load(self.head, false).ok()?;
            let saved = actual.status(&self.branch);
            if saved["current"] != true
                || saved["check"] != *check
                || check["git_head"] != self.git_head()?
                || self.branch_head(&self.branch).ok()? != self.head
            {
                return None;
            }
            self.obj.get(check["artifact"].as_str()?).ok()?;
            let (live, omitted) = Objects::inspect(&self.root).ok()?;
            if (live != actual.base && live != actual.tree) || omitted != actual.omitted {
                return None;
            }
            Some(())
        };
        if valid().is_none() {
            report["current"] = json!(false);
            report["result"] = json!("unverified");
        }
        report
    }
}
