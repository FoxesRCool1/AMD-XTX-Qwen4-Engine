//! The database file of a session, from the first look to the current format.
//! SQLite creates a missing file and deletes a WAL that lies beside an empty one. Both would cover up
//! damage, so this looks first. A change of format that older clients refuse starts with a copy.
use super::*;
use rusqlite::{ErrorCode, OpenFlags};
use std::os::unix::fs::OpenOptionsExt;

/// 5 marks the pin book of H20. Clients for 4 either refuse it or drop pins without a word.
/// 6 packs state roots and linked fields in the event transaction.
/// 7 seals typed events and plan revisions alongside the format 6 objects.
pub(super) const FORMAT: i64 = 7;
const FILE: &str = "history.sqlite";
const PART: &str = ".amd-part-copy";

/// Whether a session can start here. Data without its database is damage, never a fresh start.
pub(super) fn fresh(path: &Path) -> Result<bool> {
    let state = match fs::metadata(path.join(FILE)) {
        Ok(m) if m.len() > 0 => return Ok(false),
        Ok(_) => "empty",
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "missing",
        Err(e) => return Err(e.into()),
    };
    let wal = fs::metadata(path.join("history.sqlite-wal")).is_ok_and(|m| m.len() > 0);
    nothing_left(path, state, wal)?;
    Ok(true)
}

fn nothing_left(path: &Path, state: &str, wal: bool) -> Result<()> {
    let mut left = vec![];
    if fs::read_dir(path.join("objects")).is_ok_and(|mut d| d.next().is_some()) {
        left.push("objects".to_owned());
    }
    if wal {
        left.push("history.sqlite-wal".into());
    }
    left.extend(copies(path)?.iter().map(|p| name_of(p)));
    ensure!(
        left.is_empty(),
        "{} is {state}, but {} of an earlier session is still there. Nothing was changed. Put a copy \
         of the database back, or move the directory away to start again",
        path.join(FILE).display(),
        left.join(" and ")
    );
    Ok(())
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Databases kept from before an upgrade, oldest name first.
pub(crate) fn copies(path: &Path) -> Result<Vec<PathBuf>> {
    let mut found = vec![];
    match fs::read_dir(path) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                if is_copy(&entry.file_name().to_string_lossy()) && entry.file_type()?.is_file() {
                    found.push(entry.path());
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    found.sort();
    Ok(found)
}
pub(crate) fn is_copy(name: &str) -> bool {
    name.strip_prefix("history-v")
        .and_then(|n| n.strip_suffix(".sqlite"))
        .is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()))
}

/// SQLite only says "malformed", the system only "no space left". Name the session in both.
pub(crate) fn explain(e: anyhow::Error, path: &Path) -> anyhow::Error {
    if format!("{e:#}").contains(&*path.to_string_lossy()) {
        return e;
    }
    let code = e
        .chain()
        .find_map(|cause| cause.downcast_ref::<rusqlite::Error>())
        .map(rusqlite::Error::sqlite_error_code);
    if matches!(
        code,
        Some(Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt))
    ) {
        return e.context(format!(
            "{} is damaged. Put a copy of it back, or use another --session",
            path.join(FILE).display()
        ));
    }
    let system = code.is_some() || e.chain().any(|cause| cause.is::<std::io::Error>());
    if system {
        return e.context(format!("session in {}", path.display()));
    }
    e
}

pub(crate) fn version(db: &Connection) -> Result<i64> {
    let version: i64 = db.query_row("pragma user_version", [], |r| r.get(0))?;
    ensure!(
        (0..=FORMAT).contains(&version),
        "this session has history format {version}, this version reads up to {FORMAT}. Use a newer version, or a copy named history-v….sqlite beside it"
    );
    Ok(version)
}

/// Opens the database. Reading never creates or upgrades anything, whatever the format.
pub(super) fn open(path: &Path, write: bool, tell: Tell<'_>) -> Result<(Connection, i64)> {
    let fresh = fresh(path)?;
    ensure!(write || !fresh, "empty session");
    let mut flags = OpenFlags::default();
    flags.set(OpenFlags::SQLITE_OPEN_CREATE, write && fresh);
    let mut db = Connection::open_with_flags(path.join(FILE), flags)
        .context("cannot open the session database")?;
    let version = version(&db)?;
    if version == 0 {
        // Stopped before the first commit, or not a session at all.
        let tables: i64 = db.query_row("select count(*) from sqlite_schema", [], |r| r.get(0))?;
        ensure!(
            tables == 0,
            "{} is not a session",
            path.join(FILE).display()
        );
        nothing_left(path, "empty", false)?;
        ensure!(write, "empty session");
        db.execute_batch("pragma journal_mode=WAL")?;
    } else if write && version < FORMAT {
        announce(path, version, &copy(&db, path, version)?, tell);
    }
    if write && version < FORMAT {
        upgrade(&mut db, version, &Objects(path.join("objects")))?;
    } else if version < 3 {
        // Older sessions remain inspectable without a migration.
        db.execute_batch("create temp table retired(seq integer primary key)")?;
    }
    Ok((db, version))
}

fn announce(path: &Path, version: i64, copy: &Path, tell: Tell<'_>) {
    tell(&format!(
        "this session has history format {version} and changes to {FORMAT}, which older versions refuse"
    ));
    tell(&format!(
        "its database as it was stays in {}",
        path.join(copy).display()
    ));
    tell(&format!(
        "to go back, end the session, move {FILE} away and copy that file to its name"
    ));
}

/// All steps in one transaction: after a crash the session has the old format or the new one.
pub(super) fn upgrade(db: &mut Connection, version: i64, obj: &Objects) -> Result<()> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if version < 1 {
        tx.execute_batch(
            "create table events(seq integer primary key,branch text,parent integer,kind text,data text,state text,stable integer,created integer);
            create table heads(branch text primary key,head integer);
            create table active(branch text);
            insert into active values('main');",
        )?;
    }
    if version < 2 {
        tx.execute_batch(
            "create table if not exists reports(branch text primary key,head integer,summary text);",
        )?;
    }
    tx.execute_batch(
        "create table if not exists retired(seq integer primary key);
        create table if not exists state_objects(key text primary key, body blob not null);
        create table if not exists round_timings(seq integer primary key, data text not null);",
    )?;
    portable::create(&tx, obj, version)?;
    tx.pragma_update(None, "user_version", FORMAT)?;
    Ok(tx.commit()?)
}

/// A consistent copy of the database, WAL included. The objects stay where they are: they never change,
/// and collection keeps every one that a copy refers to.
fn copy(db: &Connection, path: &Path, version: i64) -> Result<PathBuf> {
    let dir = File::open(path)?;
    let size: u64 = db.query_row(
        "select page_count*page_size from pragma_page_count,pragma_page_size",
        [],
        |r| r.get::<_, i64>(0).map(|n| n as u64),
    )?;
    let make = || -> Result<PathBuf> {
        // The copy and the pages the upgrade itself writes.
        artifact::space(&dir, size + (1 << 16))?;
        let part = path.join(PART);
        // Also what a killed upgrade left.
        let clear = || {
            for end in ["", "-wal", "-shm", "-journal"] {
                let _ = fs::remove_file(path.join(format!("{PART}{end}")));
            }
        };
        clear();
        File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&part)?;
        let result = (|| {
            db.execute(
                "vacuum into ?",
                [part.to_str().context("path is not UTF-8")?],
            )?;
            let copied = Connection::open_with_flags(&part, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
            let count = |db: &Connection| -> rusqlite::Result<(i64, i64)> {
                db.query_row("select count(*),total(seq) from events", [], |r| {
                    Ok((r.get(0)?, r.get::<_, f64>(1)? as i64))
                })
            };
            let check: String = copied.query_row("pragma quick_check", [], |r| r.get(0))?;
            ensure!(
                check == "ok" && count(&copied)? == count(db)?,
                "the copy is incomplete"
            );
            // As every session database, also for an older client.
            copied.query_row("pragma journal_mode=WAL", [], |_| Ok(()))?;
            copied.close().map_err(|(_, e)| e)?;
            File::open(&part)?.sync_all()?;
            let data = fs::read(&part)?;
            for n in 1.. {
                let name = if n == 1 {
                    format!("history-v{version}.sqlite")
                } else {
                    format!("history-v{version}-{n}.sqlite")
                };
                let to = path.join(&name);
                if fs::read(&to).is_ok_and(|old| old == data) {
                    return Ok(name.into());
                }
                match fs::hard_link(&part, &to) {
                    Ok(()) => return Ok(name.into()),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e.into()),
                }
            }
            unreachable!("the loop ends with a free name")
        })();
        clear();
        dir.sync_all()?;
        result
    };
    make().with_context(|| {
        format!(
            "cannot copy the history of format {version} before its upgrade. The session was not changed, \
             status, diff, tree and recall still read it"
        )
    })
}

/// Reads a database that belongs to somebody else. A read-only connection would leave its side files there,
/// so a closed database is read as it is. One with a WAL is in use or crashed and has those files already.
pub(super) fn look<T>(path: &Path, read: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
    let file = artifact::open(path)?;
    ensure!(file.metadata()?.is_file(), "not a file");
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    let db = if fs::metadata(wal).is_ok_and(|m| m.len() > 0) {
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?
    } else {
        Connection::open_with_flags(
            format!(
                "file:/proc/self/fd/{}?immutable=1",
                std::os::fd::AsRawFd::as_raw_fd(&file)
            ),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
        )?
    };
    read(&db)
}

/// The states a copy refers to.
pub(super) fn states(db: &Connection) -> Result<Vec<String>> {
    let retired: bool = db.query_row(
        "select exists(select 1 from sqlite_schema where name='retired')",
        [],
        |r| r.get(0),
    )?;
    let mut query = db.prepare(if retired {
        "select distinct state from events where seq not in (select seq from retired)"
    } else {
        "select distinct state from events"
    })?;
    let keys = query
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(keys)
}
