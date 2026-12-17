//! Replay references under one SQLite snapshot. Upgrades write the new tables
//! inside the schema transaction, then read back the rows before publication.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

// The extractive compactor can elide spans or whole lines. Even after
// multiple passes the remaining fragments must occur in their original order.
fn covered(original: &str, excerpt: &str) -> bool {
    let mut remaining = original;
    for fragment in excerpt
        .lines()
        .flat_map(|line| line.split("[…]"))
        .filter(|f| !f.is_empty())
    {
        let Some((_, tail)) = remaining.split_once(fragment) else {
            return false;
        };
        remaining = tail;
    }
    true
}

#[test]
fn memory_requires_original_words_in_order() {
    let source = "alpha\nbeta\ngamma";
    assert!(covered(source, "alpha\n[…]\ngamma"));
    assert!(!covered(source, "gamma\nalpha"));
    assert!(!covered(source, "changed"));
}

fn memory(db: &Connection, obj: &Objects, id: i64, s: &State) -> Result<()> {
    let mut archives = BTreeMap::new();
    let mut indices = BTreeSet::new();
    ensure!(
        s.context["origins"].is_null() || s.context["origins"].is_array(),
        "invalid archive origins"
    );
    let origins = s.context["origins"].as_array().into_iter().flatten();
    for (i, item) in std::iter::once(&s.context["last"])
        .chain(origins)
        .enumerate()
    {
        if item.is_null() {
            continue;
        }
        let key = item["archive"].as_str().context("missing archive")?;
        let source = item["source"].as_i64().context("missing source")?;
        ensure!(source > 0 && source < id, "invalid archive revision");
        if let std::collections::btree_map::Entry::Vacant(slot) = archives.entry((source, key)) {
            let valid: bool = db.query_row(
                "select exists(select 1 from events c join events a on c.parent=a.seq
                 where a.seq=? and a.kind='before_compact' and c.kind='compact' and c.seq<=?
                 and json_extract(c.data,'$.archive')=?)",
                params![source, id, key],
                |r| r.get(0),
            )?;
            ensure!(valid, "archive source mismatch");
            slot.insert(serde_json::from_slice::<Vec<Value>>(&obj.get(key)?)?);
        }
        if i == 0 {
            continue;
        }
        let index = item["index"].as_u64().context("missing excerpt index")? as usize;
        let old = item["original_index"]
            .as_u64()
            .context("missing archive index")? as usize;
        let msg = s
            .messages
            .get(index)
            .context("excerpt outside transcript")?;
        let original = archives[&(source, key)]
            .get(old)
            .context("excerpt outside archive")?;
        ensure!(
            indices.insert(index)
                && (msg["role"] != "assistant"
                    || covered(
                        original["content"].as_str().unwrap_or_default(),
                        msg["content"].as_str().context("missing excerpt text")?
                    ))
                && msg["role"] == original["role"]
                && msg["role"] != "user"
                && msg["tool_call_id"] == original["tool_call_id"],
            "excerpt coverage mismatch"
        );
    }
    Ok(())
}

fn effect(e: &Event, data: &Value, s: &State, pending: &BTreeMap<i64, String>) -> Result<()> {
    let prior = pending.get(&e.parent);
    let id = || effect_id(data);
    match e.kind.as_str() {
        "tool_start" | "check_start" => ensure!(
            prior.is_none() && s.pending.as_deref() == Some(id()?),
            "invalid open effect"
        ),
        "tool_end" | "tool_cancelled" => ensure!(
            prior.map(String::as_str) == Some(id()?) && s.pending.is_none(),
            "unmatched tool result"
        ),
        "check_end" => ensure!(
            prior.map(String::as_str) == data["run"].as_str()
                && prior.is_some()
                && s.pending.is_none(),
            "unmatched check result"
        ),
        "apply_start" => ensure!(
            s.pending.as_deref()
                == Some(&format!(
                    "apply-{}",
                    data["path"].as_str().context("missing path")?
                )),
            "invalid apply"
        ),
        _ if s.pending.is_some() => {
            ensure!(prior == s.pending.as_ref(), "unmatched pending effect")
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn scan(db: &Connection, obj: &Objects, version: i64, write: bool) -> Result<Value> {
    let mut reader = pack::Reader::new(db, obj)?;
    let mut refs = collection::References::default();
    let mut seen = BTreeSet::new();
    let mut pending = BTreeMap::new();
    let mut archives = BTreeMap::new();
    let mut retired = BTreeSet::new();
    if version >= 3 {
        for id in db
            .prepare("select seq from retired")?
            .query_map([], |r| r.get::<_, i64>(0))?
        {
            retired.insert(id?);
        }
    }
    let mut q = db.prepare(&format!("{SELECT} order by seq"))?;
    let mut rows = q.query([])?;
    while let Some(row) = rows.next()? {
        let e = Event::read(row)?;
        let id = e.id;
        ensure!(
            id > 0
                && (if seen.is_empty() {
                    e.parent == 0
                } else {
                    seen.contains(&e.parent)
                }),
            "broken ancestry at event {id}"
        );
        let data: Value = serde_json::from_str(&e.data)?;
        ensure!(data.is_object(), "invalid event {id}");
        if e.kind == "user"
            && !data["instruction"].is_string()
            && ["input_ids", "token_ids", "tokens"]
                .iter()
                .any(|k| data[*k].is_array())
        {
            bail!("event {id} not reconstructible: token IDs without user text");
        }
        if matches!(e.kind.as_str(), "restore" | "merge" | "pick" | "compact") {
            ensure!(
                data["source"].as_i64().is_some_and(|n| seen.contains(&n)),
                "invalid event source at {id}"
            );
        }
        if let Some(rev) = data["plan_revision"].as_u64() {
            let job = data["job"].as_i64().context("missing event job")?;
            ensure!(
                db.query_row(
                    "select exists(select 1 from live_plan where job=? and revision=?)",
                    params![job, i64::try_from(rev)?],
                    |r| r.get::<_, bool>(0)
                )?,
                "missing plan revision"
            );
        }
        if retired.contains(&id) && matches!(e.kind.as_str(), "tool_start" | "check_start") {
            pending.insert(id, effect_id(&data)?.to_owned());
        }
        seen.insert(id);
        let state = if retired.contains(&id) {
            None
        } else {
            let mut s = parts::read(&mut reader, &e.state)
                .with_context(|| format!("cannot read revision {id}"))?;
            reader.loose.clear();
            reader.packed.clear();
            s.migrate_pins();
            s.validate_pins(id)?;
            ensure!(
                s.pin_sources
                    .values()
                    .all(|n| seen.contains(n) && !retired.contains(n)),
                "unknown pin source"
            );
            if e.kind == "before_compact" {
                archives.insert(id, hash(serde_json::to_vec(&s.messages)?));
            }
            if e.kind == "compact" {
                ensure!(
                    data["source"] == e.parent
                        && (retired.contains(&e.parent)
                            || archives
                                .get(&e.parent)
                                .is_some_and(|key| data["archive"] == *key)),
                    "archive does not cover source"
                );
                ensure!(
                    s.context["last"]["archive"] == data["archive"]
                        && s.context["last"]["source"] == data["source"],
                    "compaction source mismatch"
                );
            }
            if e.kind == "attach" {
                ensure!(
                    s.attachments.iter().any(|a| a["id"] == data["id"]),
                    "missing attachment reference"
                );
            }
            if e.stable {
                s.validate_commit()?;
            }
            if let Some(snapshot) = data["snapshot_id"].as_str() {
                ensure!(
                    snapshot == fingerprint(&s.tree),
                    "snapshot mismatch at {id}"
                );
            }
            effect(&e, &data, &s, &pending)?;
            if let Some(call) = &s.pending {
                pending.insert(id, call.clone());
            }
            refs.trace(obj, &s)?;
            memory(db, obj, id, &s)?;
            Some(s)
        };
        if write {
            e.write(db, state.as_ref(), &data)?;
        }
        if version < 7 && !write {
            e.body(state.as_ref(), &data)?;
        } else {
            let stored = e.check(db)?;
            if state.is_some() || write {
                ensure!(
                    stored == e.body(state.as_ref(), &data)?,
                    "event projection mismatch at {id}"
                );
            }
        }
    }
    ensure!(retired.is_subset(&seen), "unknown retired revision");
    let mut heads = 0;
    let mut open = 0;
    for row in db
        .prepare("select head from heads")?
        .query_map([], |r| r.get::<_, i64>(0))?
    {
        let id = row?;
        ensure!(
            seen.contains(&id) && !retired.contains(&id),
            "invalid branch head"
        );
        heads += 1;
        open += usize::from(pending.contains_key(&id));
    }
    if !seen.is_empty() {
        let active: i64 = db.query_row(
            "select count(*) from active join heads using(branch)",
            [],
            |r| r.get(0),
        )?;
        ensure!(active == 1, "missing active branch");
    }
    refs.verify(obj)?;
    let plans = plans::scan(db, version, write)?;
    if write || version >= 7 {
        for (table, expected) in [("journal", seen.len()), ("journal_plans", plans)] {
            let count: i64 =
                db.query_row(&format!("select count(*) from {table}"), [], |r| r.get(0))?;
            ensure!(count == expected as i64, "unexpected rows in {table}");
        }
    }
    Ok(
        json!({"events":seen.len(),"retired":retired.len(),"branches":heads,"open_effects":open,"plan_revisions":plans}),
    )
}
