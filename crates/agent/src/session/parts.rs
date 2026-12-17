//! V4 keeps a small state root per event. Large maps, messages and test
//! records are immutable objects. Lists link each item to its predecessor.
//! Old, inline roots are read as-is. Collection traces the same links as load.
use super::*;
use rusqlite::Transaction;
use std::sync::Arc;

const LISTS: [&str; 2] = ["messages", "tests"];
const FIELDS: [&str; 6] = ["book", "task", "context", "cache", "omitted", "attachments"];

// A cursor belongs to one writer and is published only after COMMIT.
// data_version changes on commits from other connections, including repairs.
// Collection invalidates the cursor before removing rows on this connection.
// A strong reference prevents address reuse while the cursor is valid.
pub(super) type Cursor = std::cell::RefCell<Option<Prefix>>;

pub(super) struct Prefix {
    count: usize,
    lineage: Arc<()>,
    head: String,
    version: i64,
}

fn list(tx: &Transaction<'_>, items: &[Value], mut previous: Option<String>) -> Result<String> {
    for item in items {
        previous = Some(pack::put(tx, &serde_json::to_vec(&(&previous, item))?)?);
    }
    previous.context("empty shared list")
}

fn append(tx: &Transaction<'_>, items: &Transcript, cursor: &Cursor) -> Result<Prefix> {
    let version = tx.query_row("pragma data_version", [], |r| r.get(0))?;
    let lineage = items.lineage();
    let (start, previous) = match cursor.take() {
        Some(prefix) if prefix.version == version && Arc::ptr_eq(&prefix.lineage, &lineage) => {
            (prefix.count, Some(prefix.head))
        }
        _ => (0, None),
    };
    let head = list(tx, &items[start..], previous)?;
    Ok(Prefix {
        count: items.len(),
        lineage,
        head,
        version,
    })
}

pub(super) fn write(
    tx: &Transaction<'_>,
    obj: &Objects,
    s: &State,
    cursor: &Cursor,
) -> Result<(String, Option<Prefix>)> {
    let mut root = serde_json::to_value(s)?;
    // State is serde(default). Do not repeat an empty pin ledger, source
    // index and absent decision on every event. Never trim revoked books.
    if s.book.revision == 0
        && s.pins.is_empty()
        && s.pin_sources.is_empty()
        && root["book"] == json!(pins::Pins::default())
    {
        root.as_object_mut().unwrap().remove("book");
        root.as_object_mut().unwrap().remove("pin_sources");
    }
    if s.decision.is_null() {
        root.as_object_mut().unwrap().remove("decision");
    }
    // Only the stored projection is sparse. State and Counts already
    // deserialize missing fields to these defaults in older readers.
    // Keep the full binding in every root, including provisional events.
    // Existing raw audit readers require the core counters, even at zero.
    let counters = root["counters"].as_object_mut().unwrap();
    for field in ["searches", "reused", "pair_rounds", "sibling_rounds"] {
        if counters.get(field).and_then(Value::as_u64) == Some(0) {
            counters.remove(field);
        }
    }
    for field in ["attachments", "omitted"] {
        if root[field].as_array().is_some_and(Vec::is_empty) {
            root.as_object_mut().unwrap().remove(field);
        }
    }
    let mut parts = json!({});
    for (name, tree) in [("base", &s.base), ("tree", &s.tree)] {
        if tree.len() <= 16 {
            root[name] = serde_json::to_value(tree)?;
            continue;
        }
        let key = fingerprint(tree);
        // Recheck the object even after a writer-local digest hit. A
        // missing or damaged map must not be silently propagated.
        if parts["base"] != key {
            tree.persist(obj)?;
        }
        parts[name] = json!(key);
    }
    // Even an array of single digits needs 2*n + 1 bytes.
    let next = if s.messages.len() < 256 && serde_json::to_vec(&s.messages)?.len() <= 512 {
        root["messages"] = json!(s.messages);
        None
    } else {
        let next = append(tx, &s.messages, cursor)?;
        parts["messages"] = json!(next.head);
        Some(next)
    };
    for name in std::iter::once("tests").chain(FIELDS) {
        let Some(value) = root.get(name) else {
            continue;
        };
        let bytes = serde_json::to_vec(value)?;
        if bytes.len() <= 512 {
            continue;
        }
        let key = if name == "tests" {
            list(tx, &s.tests, None)?
        } else {
            pack::put(tx, &bytes)?
        };
        root.as_object_mut().unwrap().remove(name);
        parts[name] = json!(key);
    }
    if !parts.as_object().unwrap().is_empty() {
        root["parts"] = parts;
    }
    Ok((pack::put(tx, &serde_json::to_vec(&root)?)?, next))
}

pub(super) fn read(reader: &mut pack::Reader<'_>, key: &str) -> Result<State> {
    let mut root = reader.read(key)?;
    let mut maps = [None, None];
    if let Some(parts) = root
        .as_object_mut()
        .context("expected state")?
        .remove("parts")
    {
        let mut shared: Option<(&str, Tree)> = None;
        for (name, key) in parts.as_object().context("invalid parts")? {
            let field = name.as_str();
            ensure!(
                (matches!(field, "base" | "tree")
                    || FIELDS.contains(&field)
                    || LISTS.contains(&field))
                    && root.get(field).is_none(),
                "unexpected shared field"
            );
            let id = key.as_str().context("missing part key")?;
            if matches!(field, "base" | "tree") {
                let tree = if let Some((prior, tree)) = &shared
                    && *prior == id
                {
                    reader.loose.push(id.to_owned());
                    tree.clone()
                } else {
                    let tree = reader.tree(id)?;
                    shared = Some((id, tree.clone()));
                    tree
                };
                maps[usize::from(field == "tree")] = Some(tree);
                continue;
            }
            let mut item = reader.read(id)?;
            if LISTS.contains(&field) {
                let mut values = Vec::new();
                loop {
                    let link = item.as_array_mut().context("invalid list link")?;
                    ensure!(link.len() == 2, "invalid list link");
                    values.push(link[1].take());
                    if link[0].is_null() {
                        break;
                    }
                    item = reader.read(link[0].as_str().context("missing part key")?)?;
                }
                values.reverse();
                item = Value::Array(values);
            }
            root[field] = item;
        }
    }
    portable::canonicalize(&mut root)?;
    let mut state: State = serde_json::from_value(root)?;
    let [base, tree] = maps;
    if let Some(base) = base {
        state.base = base;
    }
    if let Some(tree) = tree {
        state.tree = tree;
    }
    Ok(state)
}

impl Store {
    pub fn load(&self, id: i64, stable: bool) -> Result<State> {
        self.load_parts(&mut pack::Reader::new(&self.db, &self.obj)?, id, stable)
    }
    pub(super) fn load_parts(
        &self,
        reader: &mut pack::Reader<'_>,
        id: i64,
        stable: bool,
    ) -> Result<State> {
        let (key, ok, retired): (String, bool, bool) = self
            .db
            .query_row(
                "select state,stable,exists(select 1 from retired where seq=events.seq)
             from events where seq=?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .context("unknown revision")?;
        ensure!(!retired, "revision {id} expired by retention");
        ensure!(!stable || ok, "not a completed commit");
        let mut s = parts::read(reader, &key).with_context(|| {
            format!("cannot read revision {id}, use tree and restore an intact revision")
        })?;
        portable::verify(&self.db, id)?;
        s.migrate_pins();
        if s.messages.is_empty() {
            // Older /clear kept ordinal frames for messages it removed.
            s.book = s.book.compacted(0);
        }
        if ok {
            s.validate_commit()?;
        }
        Ok(s)
    }
}

#[cfg(test)]
pub(super) fn roundtrip(s: &State) -> State {
    let obj = Objects(PathBuf::new());
    let mut db = Connection::open_in_memory().unwrap();
    schema::upgrade(&mut db, 0, &obj).unwrap();
    let tx = db.transaction().unwrap();
    let (key, _) = write(&tx, &obj, s, &Cursor::default()).unwrap();
    tx.commit().unwrap();
    read(&mut pack::Reader::new(&db, &obj).unwrap(), &key).unwrap()
}

#[test]
fn prefix_checks_order_rollback_and_damage() -> Result<()> {
    let path = std::env::temp_dir().join(format!("h00-prefix-{}-{}", std::process::id(), stamp()));
    let mut db = Connection::open(&path)?;
    schema::upgrade(&mut db, 0, &Objects(PathBuf::new()))?;
    let cursor = Cursor::default();
    let mut items: Transcript = vec![json!({"key":"v","other":1})].into();
    let save = |items: &Transcript| -> Result<String> {
        let tx = db.unchecked_transaction()?;
        let next = append(&tx, items, &cursor)?;
        let head = next.head.clone();
        tx.commit()?;
        cursor.replace(Some(next));
        Ok(head)
    };
    let initial = save(&items)?;
    items.push(json!("next"));
    let tx = db.unchecked_transaction()?;
    let rolled = append(&tx, &items, &cursor)?;
    tx.rollback()?;
    assert!(cursor.borrow().is_none());
    let head = save(&items)?;
    assert_eq!(rolled.head, head);
    *items.get_mut(0).unwrap() = json!({"other":1,"key":"v"});
    assert_ne!(head, save(&items)?);
    *items.get_mut(0).unwrap() = json!({"key":"v","other":1});
    assert_eq!(head, save(&items)?);
    let mut branch = items.clone();
    branch.push(json!("branch"));
    let fork = save(&branch)?;
    items.push(json!("main"));
    assert_ne!(fork, save(&items)?);
    items.clear();
    items.extend([json!({"other":1,"key":"v"}), json!("next")]);
    assert_ne!(head, save(&items)?);
    items = serde_json::from_str(r#"[{"key":"v","other":1},"next"]"#)?;
    assert_eq!(save(&items)?, head);
    let other = Connection::open(&path)?;
    other.execute(
        "update state_objects set body=x'00' where key=?",
        [&initial],
    )?;
    assert!(save(&items).is_err());
    assert!(cursor.borrow().is_none());
    drop(other);
    drop(db);
    fs::remove_file(path)?;
    Ok(())
}

#[test]
fn sparse_roots_preserve_counters_and_binding() -> Result<()> {
    let obj = Objects(PathBuf::new());
    let mut db = Connection::open_in_memory()?;
    schema::upgrade(&mut db, 0, &obj)?;
    let mut s = State {
        binding: Some("a".repeat(64)),
        ..Default::default()
    };
    let tx = db.transaction()?;
    let (key, _) = write(&tx, &obj, &s, &Cursor::default())?;
    tx.commit()?;
    let mut reader = pack::Reader::new(&db, &obj)?;
    let encoded = reader.read(&key)?;
    assert_eq!(
        encoded["counters"],
        json!({
            "tools":0,"checks":0,"calls":0,"generated":0,"prefill":0,"cached":0
        })
    );
    assert!(encoded.get("omitted").is_none() && encoded.get("attachments").is_none());
    assert_eq!(encoded["binding"], json!(s.binding));
    let decoded = read(&mut reader, &key)?;
    assert_eq!(json!(decoded), json!(s));

    s.counters.reused = 1;
    s.counters.searches = 4;
    s.counters.sibling_rounds = 7;
    s.counters.pair_rounds = 2;
    s.omitted.push("unavailable.txt".into());
    s.attachments.push(json!({"text":"x".repeat(600)}));
    assert_eq!(json!(roundtrip(&s)), json!(s));
    Ok(())
}
