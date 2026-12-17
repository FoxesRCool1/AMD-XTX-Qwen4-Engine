//! Session creation and leases. File values move into Store on success.
//! An error before that point drops all leases in the opening scope.
use super::*;

pub(super) fn prepare(
    path: &Path,
    root: &Path,
    session: &str,
    write: bool,
    maintenance: bool,
    tell: Tell<'_>,
) -> Result<Objects> {
    let obj = Objects(path.join("objects"));
    if maintenance {
        ensure!(
            path.canonicalize()? == path,
            "refusing collection through a link"
        );
        ensure!(!schema::fresh(path)?, "missing session");
    }
    if write && !maintenance && schema::fresh(path)? {
        tell(&format!(
            "new session {session}. Messages, project files and tool results stay unencrypted in {}",
            path.display()
        ));
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&obj.0)?
    }
    ensure!(
        path.is_dir() && !path.canonicalize()?.starts_with(root),
        "missing or unsafe session"
    );
    ensure!(
        obj.0.symlink_metadata().is_ok_and(|m| m.is_dir()),
        "{} is missing. Nothing was changed. This session needs its objects",
        obj.0.display()
    );
    Ok(obj)
}

pub(super) fn lease(
    path: &Path,
    obj: &Objects,
    write: bool,
    maintenance: bool,
    wait_for_idle: Option<Duration>,
) -> Result<(Option<File>, Option<File>)> {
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
    Ok((lock, reader))
}

impl Store {
    pub(super) fn load_projection(
        &mut self,
        projection: Projection,
        version: i64,
        write: bool,
        maintenance: bool,
    ) -> Result<State> {
        let head = self.head;
        if projection == Projection::Index && version >= 2 {
            let report: Option<String> = self
                .db
                .query_row(
                    "select summary from reports where branch=? and head=?",
                    params![self.branch, head],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(text) = report {
                return Ok(State {
                    indexed: Some(serde_json::from_str(&text)?),
                    ..Default::default()
                });
            }
        }
        let state = if head == 0 {
            ensure!(write && !maintenance, "empty session");
            let (tree, omitted) = self.obj.capture(&self.root)?;
            // With all projections packed, a project without sources might
            // otherwise leave no trace if history.sqlite is lost (F29).
            // Once the schema exists it is safe to retry after a crash.
            if tree.is_empty() {
                let marker = self.obj.0.join(".history");
                match File::create_new(marker) {
                    Ok(file) => file.sync_all()?,
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e.into()),
                }
                File::open(&self.obj.0)?.sync_all()?;
            }
            let s = State {
                base: tree.clone(),
                tree,
                omitted,
                ..State::default()
            };
            self.save(&s, "snapshot", Value::Null, true)?;
            s
        } else if projection == Projection::History || maintenance {
            State::default()
        } else {
            self.load(head, false)?
        };
        Ok(state)
    }
}
