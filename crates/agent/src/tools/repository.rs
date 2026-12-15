//! Opt-in local reads. All offsets returned to the model are one-based.
use super::*;
use std::collections::BTreeMap;
use std::fmt::Write;

pub(super) const PAGE: usize = 16 * 1024;

// A colon cannot occur in an allowed snapshot path.
pub(super) fn artifact_id(a: &Value) -> Option<&str> {
    a["path"].as_str()?.strip_prefix("artifact:")
}

pub(super) fn number(a: &Value, key: &str, default: usize) -> usize {
    a[key].as_u64().map_or(default, |v| v as usize)
}

pub(super) fn read(obj: &Objects, s: &State, name: &str, a: &Value) -> Result<Value> {
    let start = number(a, "start", 1);
    let end = number(a, "end", usize::MAX);
    ensure!(start > 0 && end >= start, "inverted range");
    let mut out = json!({"snapshot":fingerprint(&s.tree)});
    let mut incomplete = false;
    let text = match name {
        "search" => search::run(obj, s, a, start, &mut out)?,
        "list_files" => list(s, a, start, &mut out),
        "read_range" => {
            if let Some(id) = artifact_id(a) {
                artifact(obj, s, id, start, end, &mut out)?;
                return Ok(out);
            }
            let path = a["path"].as_str().context("missing path")?;
            let id = s.tree.get(path).context("unknown path")?;
            out["path"] = json!(path);
            out["version"] = json!(id);
            out["start"] = json!(start);
            let contents = obj.text(id)?;
            if contents.is_empty() {
                out["note"] = json!(
                    "Existing empty file. To fill it, use this version and an empty old string."
                );
            }
            // For handles the model needs to know whether it has seen the entire
            // file, even when the requested range itself fits on one page.
            let (text, partial) = lines(&contents, start, end, &mut out);
            incomplete = s.edit_handles && partial;
            text
        }
        _ => bail!("unknown tool"),
    };
    out["artifact"] = json!(obj.put(&text)?);
    let shown = text.floor_char_boundary(PAGE.min(text.len()));
    if shown < text.len() {
        out["next_byte"] = json!(shown + 1);
    }
    out["truncated"] = json!(incomplete || shown < text.len() || out.get("next_start").is_some());
    out["preview"] = json!(&text[..shown]);
    Ok(out)
}

// Prefer whole lines. A single oversized line is still recoverable by byte
// range in its own artifact. Don't materialize every later page just to read one.
fn lines(contents: &str, start: usize, end: usize, out: &mut Value) -> (String, bool) {
    let mut text = String::new();
    for (i, line) in contents.lines().enumerate().skip(start - 1) {
        if i >= end {
            return (text, true);
        }
        let n = i + 1;
        let size = n.ilog10() as usize + 3 + line.len();
        if !text.is_empty() {
            if text.len() + 1 + size > PAGE {
                out["next_start"] = json!(n);
                return (text, true);
            }
            text.push('\n');
        }
        write!(text, "{n}: {line}").unwrap();
    }
    (text, start != 1)
}

fn list(s: &State, a: &Value, start: usize, out: &mut Value) -> String {
    let prefix = a["prefix"].as_str().unwrap_or_default();
    let paths = s
        .tree
        .keys()
        .filter(|p| p.starts_with(prefix))
        .collect::<Vec<_>>();
    let summary = paths.len() > 200 && a.get("start").is_none();
    let mut entries = Vec::new();
    if summary {
        let mut counts = BTreeMap::new();
        for path in &paths {
            if let Some(i) = path[prefix.len()..].find('/') {
                *counts.entry(&path[..prefix.len() + i + 1]).or_insert(0) += 1;
            } else {
                entries.push(path.to_string());
            }
        }
        entries.extend(counts.into_iter().map(|(dir, n)| format!("{dir} ({n})")));
        entries.sort();
        out["files"] = json!(paths.len());
        out["next_start"] = json!(1);
    } else {
        entries.extend(
            paths
                .iter()
                .skip(start - 1)
                .take(200)
                .map(|p| p.to_string()),
        );
    }
    let mut text = String::new();
    let mut next = start;
    for entry in entries.iter().take(200) {
        if text.len() + entry.len() + 1 > PAGE {
            break;
        }
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(entry);
        next += 1;
    }
    if !summary && next <= paths.len() {
        out["next_start"] = json!(next);
    }
    text
}

// Tree, revision and archive hashes share the object store. A guessed hash
// or a field supplied by an external task pipe must never authorize a read.
// Only local memoized tool results and recorded checks confer that authority.
fn artifact(
    obj: &Objects,
    s: &State,
    id: &str,
    start: usize,
    end: usize,
    out: &mut Value,
) -> Result<()> {
    ensure!(
        s.tests.iter().any(|t| t["artifact"] == id)
            || s.cache.values().any(|key| {
                obj.read_memo(key)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                    .is_some_and(|v| v["artifact"] == id)
            }),
        "unknown artifact"
    );
    let data = obj.get(id)?;
    let from = start - 1;
    ensure!(from <= data.len(), "past end of artifact");
    let mut to = end.min(data.len()).min(from + PAGE);
    // Check logs may contain non-text diagnostics. Keep offsets in original
    // bytes and use replacement characters only for actual invalid sequences.
    if let Ok(text) = std::str::from_utf8(&data) {
        ensure!(text.is_char_boundary(from), "start splits a character");
        to = text.floor_char_boundary(to);
        ensure!(to > from || from == data.len(), "end splits a character");
    }
    out["artifact"] = json!(id);
    out["start"] = json!(start);
    out["preview"] = json!(String::from_utf8_lossy(&data[from..to]));
    out["truncated"] = json!(to < end.min(data.len()));
    if out["truncated"] == true {
        out["next_start"] = json!(to + 1);
    }
    Ok(())
}
