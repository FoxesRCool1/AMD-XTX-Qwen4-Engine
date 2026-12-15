//! Branch heads and append-only event projections change in a single transaction.
use super::*;

mod collection;
mod evidence;
mod interactive;
mod parts;
mod revisions;
mod timing;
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
    pub messages: Vec<Value>,
    pub pins: Vec<String>,
    pub pin_sources: std::collections::BTreeMap<String, i64>,
    pub tests: Vec<Value>,
    pub attachments: Vec<Value>,
    pub cache: Tree,
    pub counters: Counts,
    pub context: Value,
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
pub struct Store {
    db: Connection,
    pub(crate) timing: timing::Round,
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
impl Store {
    pub fn open(
        root: &Path,
        session: &str,
        write: bool,
        projection: Projection,
        wait_for_idle: Option<Duration>,
    ) -> Result<(Self, State)> {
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
        let obj = Objects(path.join("objects"));
        let maintenance = matches!(projection, Projection::Collection | Projection::Preview);
        if maintenance {
            ensure!(
                path.canonicalize()? == path,
                "refusing collection through a link"
            );
            ensure!(path.join("history.sqlite").is_file(), "missing session");
        }
        if write && !maintenance {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&obj.0)?
        }
        ensure!(
            path.is_dir()
                && !path.canonicalize()?.starts_with(root)
                && obj.0.symlink_metadata()?.is_dir(),
            "missing or unsafe session"
        );
        let lock = if write {
            let f = if maintenance {
                File::open(path.join("writer"))?
            } else {
                File::options()
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(path.join("writer"))?
            };
            f.try_lock().context("session busy, use status or cancel")?;
            Some(f)
        } else if let Some(limit) = wait_for_idle {
            // Queue a model-backed side question behind the current writer.
            // Take the snapshot only after the lease becomes available.
            let f = File::open(path.join("writer"))?;
            let start = Instant::now();
            loop {
                match f.try_lock() {
                    Ok(()) => break,
                    Err(fs::TryLockError::WouldBlock) if start.elapsed() < limit => {
                        std::thread::sleep(Duration::from_millis(50))
                    }
                    Err(e) => return Err(e).context("session busy"),
                }
            }
            Some(f)
        } else {
            None
        };
        // Read-only commands can run during generation. Collection alone needs
        // exclusive access to objects between planning and the last unlink.
        let reader = if !write && lock.is_none() {
            let f = File::open(&obj.0)?;
            f.try_lock_shared()
                .context("session collection in progress")?;
            Some(f)
        } else {
            None
        };
        let write = write && projection != Projection::Preview;
        if write && !maintenance && crate::storage::interrupted(&path) {
            eprintln!("agent: interrupted write found, inspect with amd-engine cache list");
        }
        let db = Connection::open(path.join("history.sqlite"))?;
        let version: i64 = db.query_row("pragma user_version", [], |r| r.get(0))?;
        ensure!(version <= 4, "newer history");
        if version == 0 && write {
            db.execute_batch("pragma journal_mode=WAL;
            begin immediate;
            create table events(seq integer primary key,branch text,parent integer,kind text,data text,state text,stable integer,created integer);
            create table heads(branch text primary key,head integer);
            create table active(branch text);
            insert into active values('main');
            pragma user_version=1; commit;")?;
        }
        if version < 2 && write {
            db.execute_batch(
                "begin immediate;
            create table reports(branch text primary key,head integer,summary text);
            pragma user_version=2; commit;",
            )?;
        }
        if version < 3 {
            if write {
                db.execute_batch(
                    "begin immediate;
                    create table if not exists retired(seq integer primary key);
                    pragma user_version=3; commit;",
                )?;
            } else {
                // Older sessions remain inspectable without a migration.
                db.execute_batch("create temp table retired(seq integer primary key)")?;
            }
        }
        if write && version < 4 {
            db.execute_batch("begin immediate;
                create table if not exists round_timings(seq integer primary key, data text not null);
                pragma user_version=4; commit;")?;
        }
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
            prefix: Default::default(),
            staging: Default::default(),
            branch,
            head,
            id: format!("{project}-{session}"),
            obj,
            cancel: path.join("cancel"),
            workflow: None,
            _lock: lock,
            _reader: reader,
        };
        if projection == Projection::Index && version >= 2 {
            let report: Option<String> = store
                .db
                .query_row(
                    "select summary from reports where branch=? and head=?",
                    params![store.branch, head],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(text) = report {
                return Ok((
                    store,
                    State {
                        indexed: Some(serde_json::from_str(&text)?),
                        ..Default::default()
                    },
                ));
            }
        }
        let state = if head == 0 {
            ensure!(write && !maintenance, "empty session");
            let (tree, omitted) = store.obj.capture(root)?;
            let s = State {
                base: tree.clone(),
                tree,
                omitted,
                ..State::default()
            };
            store.save(&s, "snapshot", Value::Null, true)?;
            s
        } else if projection == Projection::History || maintenance {
            State::default()
        } else {
            store.load(head, false)?
        };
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
        Ok(db.query_row("with recursive path(seq,parent,stable) as (
            select seq,parent,stable from events where seq=? union all
            select e.seq,e.parent,e.stable from events e join path on path.parent=e.seq where path.stable=0)
            select seq from path where stable limit 1",[head],|r|r.get(0))?)
    }
    pub fn branch_head(&self, name: &str) -> Result<i64> {
        Ok(self
            .db
            .query_row("select head from heads where branch=?", [name], |r| {
                r.get(0)
            })?)
    }
    pub fn pin(&mut self, s: &mut State, pin: &str) -> Result<()> {
        if !s.pins.iter().any(|a| a == pin) {
            s.pins.push(pin.into());
            // Pin commands hold the exclusive session lease, outside any
            // child workflow. Events are never deleted or renumbered.
            let source =
                self.db
                    .query_row("select coalesce(max(seq),0)+1 from events", [], |row| {
                        row.get(0)
                    })?;
            s.pin_sources.insert(pin.into(), source);
        }
        self.save(s, "/pin", json!({"value":pin}), true)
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
        Ok(s)
    }
}
