//! V4 keeps a small state root per event. Large maps, messages and test
//! records are immutable objects. Lists link each item to its predecessor.
//! Old, inline roots are read as-is. Collection traces the same links as load.
use super::*;

const LISTS: [&str; 2] = ["messages", "tests"];
const FIELDS: [&str; 6] = ["book", "task", "context", "cache", "omitted", "attachments"];

// A growing array of all prior hashes would itself cost O(history)
// bytes on every append. Store one backwards link per new item instead.
fn list(obj: &Objects, items: &[Value]) -> Result<String> {
    let mut previous = None;
    for item in items {
        previous = Some(obj.put(serde_json::to_vec(&(&previous, item))?)?);
    }
    previous.context("empty shared list")
}

pub(super) fn write(obj: &Objects, s: &State) -> Result<String> {
    let mut root = serde_json::to_value(s)?;
    let mut parts = json!({});
    for (name, tree) in [("base", &s.base), ("tree", &s.tree)] {
        if tree.len() <= 16 {
            root[name] = serde_json::to_value(tree)?;
            continue;
        }
        let key = fingerprint(tree);
        // Recheck the object even after a writer-local digest hit. A
        // missing or damaged map must not be silently propagated.
        if parts["base"] != key && obj.get(&key).is_err() {
            ensure!(obj.put(serde_json::to_vec(tree)?)? == key, "changed tree");
        }
        parts[name] = json!(key);
    }
    for name in LISTS.into_iter().chain(FIELDS) {
        let bytes = serde_json::to_vec(&root[name])?;
        if bytes.len() <= 512 {
            continue;
        }
        let key = if LISTS.contains(&name) {
            list(obj, root[name].as_array().context("missing list")?)?
        } else {
            obj.put(bytes)?
        };
        root.as_object_mut().unwrap().remove(name);
        parts[name] = json!(key);
    }
    if !parts.as_object().unwrap().is_empty() {
        root["parts"] = parts;
    }
    obj.put(serde_json::to_vec(&root)?)
}

pub(super) fn read(obj: &Objects, key: &str) -> Result<(State, Vec<String>)> {
    let mut root: Value = serde_json::from_slice(&obj.get(key)?)?;
    let mut refs = vec![];
    if let Some(parts) = root
        .as_object_mut()
        .context("expected state")?
        .remove("parts")
    {
        let mut get = |value: &Value| -> Result<Value> {
            let id = value.as_str().context("missing part key")?;
            refs.push(id.to_owned());
            Ok(serde_json::from_slice(&obj.get(id)?)?)
        };
        for (name, key) in parts.as_object().context("invalid parts")? {
            let field = name.as_str();
            ensure!(
                (matches!(field, "base" | "tree")
                    || FIELDS.contains(&field)
                    || LISTS.contains(&field))
                    && root.get(field).is_none(),
                "unexpected shared field"
            );
            let mut item = get(key)?;
            if LISTS.contains(&field) {
                let mut values = Vec::new();
                loop {
                    let link = item.as_array_mut().context("invalid list link")?;
                    ensure!(link.len() == 2, "invalid list link");
                    values.push(link[1].take());
                    if link[0].is_null() {
                        break;
                    }
                    item = get(&link[0])?;
                }
                values.reverse();
                item = Value::Array(values);
            }
            root[field] = item;
        }
    }
    Ok((serde_json::from_value(root)?, refs))
}

impl Store {
    pub fn load(&self, id: i64, stable: bool) -> Result<State> {
        Ok(self.load_parts(id, stable)?.0)
    }
    pub(super) fn load_parts(&self, id: i64, stable: bool) -> Result<(State, Vec<String>)> {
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
        let (mut s, refs) = parts::read(&self.obj, &key).with_context(|| {
            format!("cannot read revision {id}, use tree and restore an intact revision")
        })?;
        s.migrate_pins();
        if ok {
            s.validate_commit()?;
        }
        Ok((s, refs))
    }
}
