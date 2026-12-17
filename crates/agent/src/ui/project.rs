//! Interactive, empty-directory default. Keep the authority in this invocation,
//! separate from persisted snapshots and from backend-supplied permissions.
use super::*;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use workspace::Tree;

#[derive(Default)]
pub(super) struct Project {
    directory: Option<fs::File>,
    saved: Tree,
    session: String,
    branch: String,
}

impl Project {
    pub fn open(chat: &Chat, enabled: bool) -> Self {
        if !enabled
            || !chat.s.base.is_empty()
            || !chat.s.tree.is_empty()
            || !chat.s.omitted.is_empty()
            || chat.s.pending.is_some()
        {
            return Self::default();
        }
        let directory = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(&chat.root)
            .ok()
            .filter(|f| {
                Self::path(f)
                    .read_dir()
                    .is_ok_and(|mut dir| dir.next().is_none())
            });
        Self {
            directory,
            saved: Tree::new(),
            session: chat.db.id.clone(),
            branch: chat.db.branch.clone(),
        }
    }

    fn path(dir: &fs::File) -> PathBuf {
        format!("/proc/self/fd/{}/.", dir.as_raw_fd()).into()
    }

    pub fn permissions(&mut self, chat: &mut Chat, ui: &mut Ui) {
        if self.directory.is_none() {
            return;
        }
        let policy = &mut chat.opts.policy;
        if self.session != chat.db.id || self.branch != chat.db.branch {
            self.directory = None;
            policy.edit = false;
            policy.edit_handles = false;
            policy.new_project = false;
            ui.log.add(
                Role::Status,
                "History changed. Automatic file saving is off.",
            );
            return;
        }
        let enabled = !chat.engine.config.is_null()
            && chat.engine.config["text_only"] != true
            && !chat.backend.no_tools();
        if enabled && !policy.new_project {
            ui.log.add(
                Role::AutoSave,
                "Empty project · file edits save automatically after completed turns. /permissions",
            );
        }
        policy.new_project = enabled;
        policy.edit = enabled;
        policy.edit_handles = enabled;
    }

    pub fn complete(
        &mut self,
        chat: &mut Chat,
        line: &str,
        before: &Tree,
        result: &mut Result<Value>,
        ui: &mut Ui,
    ) {
        let active = chat.opts.policy.new_project;
        self.permissions(chat, ui);
        let Ok(data) = result else { return };
        if !active
            || !chat.opts.policy.new_project
            || chat.s.tree == *before
            || chat.s.ending.is_some()
            || chat.s.pending.is_some()
            || output::incomplete(data).is_some()
            || !data["answer"].is_string()
            || (chat::command_line(line)
                && !matches!(
                    line.split_whitespace().next(),
                    Some("/run" | "/resume" | "/submit")
                ))
        {
            return;
        }
        let mut notes = vec![];
        let tree = chat.s.tree.clone();
        for (name, id) in &tree {
            if before.get(name) == Some(id) || self.saved.get(name) == Some(id) {
                continue;
            }
            match self.save(chat, name) {
                Ok(()) => {
                    self.saved.insert(name.clone(), id.clone());
                    notes.push(format!("Saved {name}"));
                }
                Err(e) => {
                    data["save_failed"] = json!(true);
                    ui.log
                        .add(Role::Error, &format!("Save failed for {name} · {e:#}"));
                    if chat.s.pending.is_some() {
                        break;
                    }
                }
            }
        }
        if !notes.is_empty() {
            let previous = data["notes"].take();
            let mut merged = previous.as_array().cloned().unwrap_or_default();
            merged.extend(notes.into_iter().map(Value::String));
            data["notes"] = Value::Array(merged);
        }
    }

    fn save(&self, chat: &mut Chat, name: &str) -> Result<()> {
        let dir = self.directory.as_ref().context("project closed")?;
        let root = Self::path(dir);
        let here = chat.root.symlink_metadata()?;
        let pinned = dir.metadata()?;
        ensure!(
            (here.dev(), here.ino()) == (pinned.dev(), pinned.ino()),
            "project directory changed"
        );
        ensure!(
            !name.contains('/') && workspace::path_ok(name),
            "invalid project path"
        );
        if !self.saved.contains_key(name) {
            ensure!(
                root.join(name)
                    .symlink_metadata()
                    .is_err_and(|e| e.kind() == io::ErrorKind::NotFound),
                "path already exists"
            );
        }
        chat.db
            .apply_against(&mut chat.s, &root, name, &self.saved)?;
        Ok(())
    }
}
