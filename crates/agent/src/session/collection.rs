//! Rebuild counts from immutable projections under the session lease. No
//! incremental counter can drift when the process dies between put and save.
use super::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Default)]
struct References {
    counts: HashMap<String, usize>,
    caches: HashSet<String>,
    archives: HashSet<String>,
}

impl References {
    fn add(&mut self, key: &str) {
        *self.counts.entry(key.to_owned()).or_default() += 1;
    }

    fn result(&mut self, output: &Value) {
        for k in ["artifact", "version"] {
            if let Some(key) = output[k].as_str() {
                self.add(key);
            }
        }
    }

    fn messages(&mut self, messages: &[Value]) -> Result<()> {
        revisions::validate_messages(messages)?;
        for message in messages {
            if message["role"] == "tool" {
                let text = message["content"].as_str().context("missing result")?;
                // Older omission events used this exact plain-text marker.
                if text == "Output omitted by user. Consult original snapshot if needed." {
                    continue;
                }
                let mut output: Value = serde_json::from_str(text)?;
                // Short handles in model messages never identify stored objects.
                // Keep verifying full versions in trees, memos and ordinary results.
                if matches!(
                    message["name"].as_str(),
                    Some("read_range" | "apply_patch" | "write_file")
                ) && output["version"]
                    .as_str()
                    .is_some_and(|v| v.len() == 12 && v.bytes().all(|b| b.is_ascii_hexdigit()))
                {
                    output["version"] = Value::Null;
                }
                // Remote task-pipe responses have their own external namespace.
                if output["snapshot"].is_string() {
                    self.result(&output);
                }
            }
        }
        Ok(())
    }

    fn trace(&mut self, obj: &Objects, state: &State) -> Result<()> {
        for key in state.base.values().chain(state.tree.values()) {
            self.add(key);
        }
        for item in &state.attachments {
            self.add(item["id"].as_str().context("attachment without id")?);
            if let Some(text) = item["text"].as_str() {
                self.add(text);
            }
        }
        for test in &state.tests {
            self.result(test);
        }
        self.messages(&state.messages)?;
        let origins = state.context["origins"].as_array().into_iter().flatten();
        for item in std::iter::once(&state.context["last"]).chain(origins) {
            if item.is_null() {
                continue;
            }
            let key = item["archive"]
                .as_str()
                .context("missing archive reference")?;
            self.add(key);
            if self.archives.insert(key.to_owned()) {
                let archive: Vec<Value> = serde_json::from_slice(&obj.get(key)?)?;
                self.messages(&archive)?;
            }
        }
        for key in state.cache.values() {
            if obj.get(key).is_ok() {
                self.add(key);
            }
            if self.caches.insert(key.clone())
                && let Ok(bytes) = obj.read_memo(key)
            {
                let result = serde_json::from_slice(&bytes)?;
                self.result(&result);
            }
        }
        Ok(())
    }

    fn verify(&self, obj: &Objects) -> Result<()> {
        for key in self.counts.keys() {
            if !self.caches.contains(key) && !self.archives.contains(key) {
                obj.get(key)
                    .with_context(|| format!("unreadable referenced object {key}"))?;
            }
        }
        Ok(())
    }
}

// Even an unreferenced hash-shaped filename can belong to a user.
// Preserve legacy unmarked files and any open or mapped object.
fn removable(path: &Path, key: &str) -> Option<File> {
    let f = artifact::open(path).ok()?;
    (artifact::owned(&f, &format!("object:{key}"))
        && artifact::exclusive(&f)
        && artifact::same(&f, path)
        && artifact::leased(&f))
    .then_some(f)
}

struct Revision {
    key: String,
    stable: bool,
    source: Option<i64>,
}

impl Store {
    pub(crate) fn verify_objects(&self, state: &mut State) -> Result<()> {
        // A read memo is replaceable. Missing source files, archives and
        // evidence, in contrast, must stop a restore before moving the head.
        state.cache.retain(|_, key| self.obj.read_memo(key).is_ok());
        let mut refs = References::default();
        refs.trace(&self.obj, state)?;
        refs.verify(&self.obj)
    }

    pub fn collect(&mut self, keep: Option<usize>, apply: bool) -> Result<Value> {
        ensure!(self._lock.is_some(), "collection requires the writer lease");
        let directory = File::open(&self.obj.0)?;
        directory.try_lock().context("session has active readers")?;
        let mut live = BTreeSet::new();
        let mut pending = Vec::new();
        let mut revisions = BTreeMap::new();
        let mut per_branch = HashMap::<String, usize>::new();
        {
            // Fork points, unfinished heads and the last usable recovery
            // point on every branch (including role branches) are roots.
            let mut heads = self.db.prepare("select head from heads")?;
            for head in heads.query_map([], |r| r.get::<_, i64>(0))? {
                let id = head?;
                pending.extend([id, Self::settled_id(&self.db, id)?]);
            }
            let mut query = self.db.prepare(
                "select e.seq,e.state,e.branch,e.stable,e.kind,e.parent,p.branch,
                    case when e.kind in ('merge','restore','pick') then cast(json_extract(e.data,'$.source') as integer) end,
                    retired.seq is not null
                 from events e left join events p on e.parent=p.seq
                 left join retired on retired.seq=e.seq order by e.seq desc")?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                let id = row.get(0)?;
                let branch: String = row.get(2)?;
                let stable: bool = row.get(3)?;
                let kind: String = row.get(4)?;
                if row
                    .get::<_, Option<String>>(6)?
                    .is_some_and(|parent| parent != branch)
                {
                    pending.push(row.get(5)?);
                }
                // The first event on a fork can itself expire. Its parent
                // remains the fork point on subsequent collections.
                if row.get::<_, bool>(8)? {
                    continue;
                }
                if stable {
                    let n = per_branch.entry(branch).or_default();
                    *n += 1;
                    if keep.is_none_or(|k| *n <= k) || kind == "snapshot" {
                        pending.push(id);
                    }
                }
                revisions.insert(
                    id,
                    Revision {
                        key: row.get(1)?,
                        stable,
                        source: row.get(7)?,
                    },
                );
            }
        }

        let mut refs = References::default();
        while let Some(id) = pending.pop() {
            if !live.insert(id) {
                continue;
            }
            let rev = revisions.get(&id).context("missing retained revision")?;
            let (state, parts) = self.load_parts(id, false)?;
            for key in parts {
                refs.add(&key);
            }
            pending.extend(state.pin_sources.values().copied());
            pending.extend(rev.source);
            refs.add(&rev.key);
            refs.trace(&self.obj, &state)?;
        }
        refs.verify(&self.obj)?;

        let mut unused = vec![];
        let mut bytes = 0u64;
        for entry in fs::read_dir(&self.obj.0)? {
            let entry = entry?;
            let Ok(key) = entry.file_name().into_string() else {
                continue;
            };
            if key.len() == 64
                && key
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                && !refs.counts.contains_key(&key)
                && entry.file_type()?.is_file()
                && let Some(file) = removable(&entry.path(), &key)
            {
                bytes += file.metadata()?.len();
                unused.push((entry.path(), key));
            }
        }
        let expired: Vec<i64> = revisions
            .iter()
            .filter_map(|(&id, rev)| (rev.stable && !live.contains(&id)).then_some(id))
            .collect();
        if apply {
            // Commit the expiration first. Interruption can leave unreferenced
            // blobs, never a retained revision pointing to a swept object.
            let tx = self.db.transaction()?;
            {
                let mut retire = tx.prepare("insert into retired(seq) values(?)")?;
                for id in revisions.keys().filter(|id| !live.contains(id)) {
                    retire.execute([id])?;
                }
            }
            tx.commit()?;
            for (path, key) in &unused {
                let _lease = removable(path, key).context("object identity or use changed")?;
                fs::remove_file(path)?;
            }
            directory.sync_all()?;
        }
        Ok(json!({
            "applied": apply, "keep_per_branch": keep, "expired_commits": expired,
            "expired_projections": revisions.len()-live.len(), "retained_projections":live.len(),
            "retained_objects":refs.counts.len(), "shared_objects":refs.counts.values().filter(|&&n|n>1).count(),
            "references":refs.counts.values().sum::<usize>(),
            "unused_objects":unused.len(), "unused_bytes":bytes
        }))
    }
}

#[test]
fn legacy_views_keep_real_references_and_reject_malformed_results() {
    let group = |content: &str| {
        [
            json!({"role":"assistant","tool_calls":[{"id":"read","function":{"name":"read_range"}}]}),
            json!({"role":"tool","tool_call_id":"read","name":"read_range","content":content}),
        ]
    };
    let mut refs = References::default();
    refs.messages(&group(
        "Output omitted by user. Consult original snapshot if needed.",
    ))
    .unwrap();
    assert!(refs.messages(&group("broken result")).is_err());
    let artifact = hash("preview");
    let version = hash("file");
    for id in [&version[..12], &version] {
        let result = json!({"snapshot":"snapshot","artifact":artifact,"version":id});
        refs.messages(&group(&result.to_string())).unwrap();
    }
    assert_eq!(refs.counts.len(), 2);
    assert_eq!(refs.counts[&artifact], 2);
    assert_eq!(refs.counts[&version], 1);
}
