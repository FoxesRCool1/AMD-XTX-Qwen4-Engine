//! Format 6 stores projection bytes under their original SHA-256 keys.
//! Only the session transaction writes rows. Workspace files, evidence,
//! archives and pre-upgrade objects keep their independent file lifetime.
use super::*;

pub(super) fn put(tx: &rusqlite::Transaction<'_>, bytes: &[u8]) -> Result<String> {
    let key = hash(bytes);
    // Compare even on deduplication. Never publish a reference to a damaged row.
    let inserted = tx
        .prepare_cached(
            "insert into state_objects(key,body) values(?,?) on conflict(key) do nothing",
        )?
        .execute(params![key, bytes])?;
    if inserted == 0 {
        ensure!(
            lookup(tx, &key)?.as_deref() == Some(bytes),
            "damaged state object {key}"
        );
    }
    Ok(key)
}

fn lookup(db: &Connection, key: &str) -> Result<Option<Vec<u8>>> {
    Ok(db
        .prepare_cached("select body from state_objects where key=?")?
        .query_row([key], |r| r.get(0))
        .optional()?)
}

pub(super) fn available(db: &Connection) -> Result<bool> {
    let version: i64 = db.query_row("pragma user_version", [], |row| row.get(0))?;
    ensure!(
        version <= schema::FORMAT,
        "unknown history format {version}"
    );
    Ok(version >= 6)
}

pub(super) struct Reader<'a> {
    db: Option<&'a Connection>,
    obj: &'a Objects,
    known: Option<[&'a Tree; 2]>,
    pub loose: Vec<String>,
    pub packed: std::collections::HashMap<String, usize>,
}

impl<'a> Reader<'a> {
    pub fn new(db: &'a Connection, obj: &'a Objects) -> Result<Self> {
        Ok(Self {
            db: available(db)?.then_some(db),
            obj,
            known: None,
            loose: vec![],
            packed: Default::default(),
        })
    }

    pub fn with_workspace(mut self, state: &'a State) -> Self {
        self.known = Some([&state.base, &state.tree]);
        self
    }

    pub fn tree(&mut self, key: &str) -> Result<Tree> {
        self.loose.push(key.into());
        // Preserve the full disk read and hash check. Skip decoding a
        // potentially large map only when its canonical bytes are identical.
        let bytes = self.obj.get(key)?;
        for tree in self.known.into_iter().flatten() {
            if tree.matches_bytes(&bytes) {
                return Ok(tree.clone());
            }
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub fn read(&mut self, key: &str) -> Result<Value> {
        let data = if let Some(db) = self.db
            && let Some(data) = lookup(db, key)?
        {
            ensure!(hash(&data) == key, "damaged state object {key}");
            *self.packed.entry(key.into()).or_default() += 1;
            data
        } else {
            self.loose.push(key.into());
            self.obj.get(key)?
        };
        Ok(serde_json::from_slice(&data)?)
    }
}

#[test]
fn matching_workspace_still_requires_an_intact_object() -> Result<()> {
    let path = std::env::temp_dir().join(format!("map-read-{}-{}", std::process::id(), stamp()));
    fs::create_dir(&path)?;
    let obj = Objects(path.clone());
    let db = Connection::open_in_memory()?;
    let mut state = State::default();
    state.tree.insert("src/a.rs".into(), hash("test"));
    let key = obj.put(serde_json::to_vec(&state.tree)?)?;
    let other = obj.put(b"{}")?;
    let mut reader = Reader::new(&db, &obj)?.with_workspace(&state);
    assert_eq!(reader.tree(&key)?, state.tree);
    assert!(reader.tree(&other)?.is_empty());
    fs::write(path.join(&key), "{}")?;
    assert!(reader.tree(&key).is_err());
    fs::remove_dir_all(path)?;
    Ok(())
}

#[test]
fn ma08_million_bytes_are_lossless_without_enlarging_the_window() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    db.execute_batch("pragma user_version=7; create table state_objects(key text primary key,body blob not null);")?;
    let text = "ü🌲ab".repeat(131072);
    assert_eq!(text.len(), 1 << 20);
    let bytes = serde_json::to_vec(&text)?;
    let tx = db.transaction()?;
    let key = put(&tx, &bytes)?;
    assert_eq!(key, put(&tx, &bytes)?);
    tx.commit()?;
    let obj = Objects(PathBuf::new());
    let restored = Reader::new(&db, &obj)?.read(&key)?;
    assert_eq!(restored, text);
    let plan = budget::Plan::new(&json!({"seq_ctx":4096}), 64, false, 0)?;
    assert!(
        plan.check(restored.as_str().unwrap().chars().count())
            .is_err()
    );
    db.execute("update state_objects set body=x'00'", [])?;
    assert!(Reader::new(&db, &obj)?.read(&key).is_err());
    Ok(())
}
