//! Branch heads and append-only event projections change in a single transaction.
use super::*;

mod collection;
mod evidence;
mod interactive;
mod opening;
mod pack;
mod parts;
mod pins;
pub(crate) mod portable;
mod revisions;
pub(crate) mod schema;
mod selection;
#[cfg(test)]
mod swarm_tests;
mod timing;
mod transcript;
use transcript::Transcript;
mod workflow;
pub(crate) use revisions::validate_messages;

pub use revisions::Projection;
use rusqlite::{Connection, OptionalExtension, params};
use std::fs::{self, File};
use std::os::unix::fs::DirBuilderExt;
use workspace::{Objects, Tree, fingerprint};
#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct State {
    #[serde(skip)]
    pub indexed: Option<Value>,
    /// Which system prompt was used for this turn. No read authority is persisted.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub edit_handles: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub close_turns: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub repo_tools: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ending: Option<String>,
    // Encoded by parts::write without serializing unchanged file maps.
    #[serde(skip_serializing)]
    pub base: Tree,
    #[serde(skip_serializing)]
    pub tree: Tree,
    /// Source-like workspace files that the snapshot leaves out. A check runs without them.
    pub omitted: Vec<String>,
    // parts::write links messages directly without cloning the full transcript.
    #[serde(skip_serializing)]
    pub messages: Transcript,
    pub pins: Vec<String>,
    pub book: pins::Pins,
    pub pin_sources: std::collections::BTreeMap<String, i64>,
    pub tests: Vec<Value>,
    pub attachments: Vec<Value>,
    pub cache: Tree,
    pub counters: Counts,
    pub context: Value,
    /// Only identifies the owner of the last cache observation. Never grants authority.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binding: Option<String>,
    pub task: String,
    pub pending: Option<String>,
    pub turn: u64,
    pub decision: Value,
}
#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Counts {
    pub calls: u64,
    pub searches: u64,
    pub checks: u64,
    pub generated: u64,
    pub prefill: u64,
    pub tools: u64,
    pub reused: u64,
    pub cached: u64,
    pub pair_rounds: u64,
    pub sibling_rounds: u64,
}
impl State {
    pub fn status(&self, branch: &str) -> Value {
        if let Some(report) = &self.indexed {
            return report.clone();
        }
        let snap = fingerprint(&self.tree);
        let last = self.tests.last();
        let current = last
            .is_some_and(|t| t["snapshot"] == snap && t["branch"] == branch && t["valid"] == true)
            && self.pending.is_none();
        let result = if !current {
            "unverified"
        } else if last.unwrap()["passed"] == true {
            "check passed"
        } else {
            "check failed"
        };
        let mut report = json!({"snapshot":snap,"changed":self.base!=self.tree,"check":last,"current":current,"result":result,"pending":self.pending,"counters":self.counters,"turn":self.turn,"index_reads":1});
        if let Some(ending) = &self.ending {
            report["ending"] = json!(ending);
        }
        report
    }
}
/// Where a notice goes: the error output, or a line of the terminal.
pub type Tell<'a> = &'a mut dyn FnMut(&str);

pub struct Store {
    #[cfg(feature = "probe4")]
    pub(crate) probe: Option<backend::probe4::Snapshot>,
    pub(crate) side_header: Option<std::sync::Arc<live::side::Header>>,
    pub(crate) side_thread: live::side::Thread,
    db: Connection,
    pub(crate) timing: timing::Round,
    cursor: parts::Cursor,
    pub(crate) prefix: backend::Prefix,
    pub(crate) staging: check::Staging,
    root: PathBuf,
    pub obj: Objects,
    pub branch: String,
    pub head: i64,
    pub id: String,
    pub cancel: PathBuf,
    pub(crate) workflow: Option<i64>,
    _lock: Option<File>,
    _reader: Option<File>,
}
pub fn name(s: &str) -> Result<()> {
    ensure!(
        !s.is_empty()
            && s.len() <= 64
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)),
        "invalid name"
    );
    Ok(())
}
/// Where a session of this project lives. Never inside the project.
pub fn place(root: &Path, session: &str) -> Result<PathBuf> {
    name(session)?;
    let home = std::env::var_os("AMD_AGENT_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".local/state/amd-engine")
        });
    ensure!(home.is_absolute(), "set AMD_AGENT_HOME outside project");
    let project = hash(root.as_os_str().as_encoded_bytes());
    let path = home.join(&project).join(session);
    ensure!(!path.starts_with(root), "store inside project");
    Ok(path)
}
impl Store {
    pub fn open(
        root: &Path,
        session: &str,
        write: bool,
        projection: Projection,
        wait_for_idle: Option<Duration>,
        tell: Tell<'_>,
    ) -> Result<(Self, State)> {
        let path = place(root, session)?;
        Self::open_at(&path, root, session, write, projection, wait_for_idle, tell)
            .map_err(|e| schema::explain(e, &path))
    }
    fn open_at(
        path: &Path,
        root: &Path,
        session: &str,
        write: bool,
        projection: Projection,
        wait_for_idle: Option<Duration>,
        tell: Tell<'_>,
    ) -> Result<(Self, State)> {
        let maintenance = matches!(projection, Projection::Collection | Projection::Preview);
        let obj = opening::prepare(path, root, session, write, maintenance, tell)?;
        let (lock, reader) = opening::lease(path, &obj, write, maintenance, wait_for_idle)?;
        let write = write && projection != Projection::Preview;
        if write && !maintenance && crate::storage::interrupted(path) {
            tell("interrupted write found, inspect with crimson cache list");
        }
        let (db, version) = schema::open(path, write, tell)?;
        let branch = db.query_row("select branch from active", [], |r| r.get::<_, String>(0))?;
        let head = db
            .query_row("select head from heads where branch=?", [&branch], |r| {
                r.get(0)
            })
            .optional()?
            .unwrap_or(0);
        let mut store = Self {
            root: root.to_owned(),
            db,
            timing: Default::default(),
            cursor: Default::default(),
            #[cfg(feature = "probe4")]
            probe: None,
            side_header: None,
            side_thread: Default::default(),
            prefix: Default::default(),
            staging: Default::default(),
            branch,
            head,
            id: format!("{}-{session}", hash(root.as_os_str().as_encoded_bytes())),
            obj,
            cancel: path.join("cancel"),
            workflow: None,
            _lock: lock,
            _reader: reader,
        };
        let state = store.load_projection(projection, version, write, maintenance)?;
        Ok((store, state))
    }
    pub fn settled(&self) -> Result<(i64, State)> {
        self.settled_at(self.head)
    }
    /// The last completed commit at or before `head`.
    pub fn settled_at(&self, head: i64) -> Result<(i64, State)> {
        let id = Self::settled_id(&self.db, head)?;
        Ok((id, self.load(id, true)?))
    }
    fn settled_id(db: &Connection, head: i64) -> Result<i64> {
        Ok(db.prepare_cached("with recursive path(seq,parent,stable) as (
            select seq,parent,stable from events where seq=? union all
            select e.seq,e.parent,e.stable from events e join path on path.parent=e.seq where path.stable=0)
            select seq from path where stable limit 1")?.query_row([head],|r|r.get(0))?)
    }
    pub fn branch_head(&self, name: &str) -> Result<i64> {
        Ok(self
            .db
            .query_row("select head from heads where branch=?", [name], |r| {
                r.get(0)
            })?)
    }
    // Retain the lease through worker teardown, even if the CLI cancels while saving.
    #[cfg(feature = "native")]
    pub fn checkpoint(&self) -> Result<(PathBuf, File)> {
        let lock = self._lock.as_ref().context("missing session lease")?;
        Ok((self.obj.0.parent().unwrap().to_owned(), lock.try_clone()?))
    }
    pub fn child(&self, branch: String) -> Result<Self> {
        let lock = self
            ._lock
            .as_ref()
            .context("missing parent lock")?
            .try_clone()?;
        Ok(Self {
            root: self.root.clone(),
            timing: Default::default(),
            cursor: Default::default(),
            #[cfg(feature = "probe4")]
            probe: None,
            side_header: None,
            side_thread: Default::default(),
            prefix: Default::default(),
            staging: Default::default(),
            db: Connection::open(self.db.path().context("missing path")?)?,
            obj: self.obj.clone(),
            id: self.id.clone(),
            branch,
            head: self.head,
            cancel: self.cancel.clone(),
            workflow: None,
            _lock: Some(lock),
            _reader: None,
        })
    }
    pub fn switch(&mut self, target: &str, fork: bool) -> Result<State> {
        name(target)?;
        ensure!(!target.starts_with("role-"), "reserved role name");
        let id = if fork {
            self.head
        } else {
            self.branch_head(target)?
        };
        // A branch whose last run failed or was cancelled ends in an unfinished event. Coming
        // back to it gives the state its own next command would have loaded. A fork still
        // needs a completed commit.
        let mut s = self.load(id, fork)?;
        self.verify_objects(&mut s)?;
        let mut report = s.status(target);
        let last = Self::settled_id(&self.db, id)?;
        if id != last {
            report["last_completed"] = json!(last);
        }
        let tx = self.db.transaction()?;
        if fork {
            tx.execute("insert into heads values(?,?)", params![target, id])?;
        }
        tx.execute("update active set branch=?", [target])?;
        tx.execute(
            "insert or replace into reports values(?,?,?)",
            params![target, id, report.to_string()],
        )?;
        tx.commit()?;
        self.head = id;
        self.branch = target.into();
        self.side_header = None;
        self.side_thread = Default::default();
        Ok(s)
    }
}
