//! Turn-scoped read handles. Only full object IDs authorize a write.
//! All offsets for a replacement group refer to the same immutable object.
use super::*;
pub type Reads = std::collections::BTreeMap<String, Read>;

pub struct Read {
    version: String,
    complete: Option<String>,
}

const SMALL: usize = 16 * 1024;
const MAX_EDITS: usize = 32;

pub(super) fn schemas() -> [Value; 2] {
    let string = json!({"type":"string"});
    let pair = json!({"type":"object","properties":{"old":string,"new":string},
        "required":["old","new"],"additionalProperties":false});
    [
        json!({"type":"function","function":{
            "name":"apply_patch",
            "description":"After read_range, replace one exact, unique old string with new. Or supply replacements for simultaneous non-overlapping edits. Omit version to use the last read.",
            "parameters":{"type":"object","properties":{"path":string,"old":string,"new":string,
                "replacements":{"type":"array","items":pair,"minItems":1,"maxItems":MAX_EDITS},
                "version":string},"required":["path"],"additionalProperties":false}
        }}),
        json!({"type":"function","function":{
            "name":"write_file",
            "description":"Create a new file, or replace a file up to 16 KiB after a complete, untruncated read_range. For partial reads use apply_patch. Supply the entire content. Omit version to use the last read.",
            "parameters":{"type":"object","properties":{"path":string,"content":string,"version":string},
                "required":["path","content"],"additionalProperties":false}
        }}),
    ]
}

pub(super) fn validate_replacements(value: &Value) -> Result<()> {
    let items = value.as_array().context("invalid replacements")?;
    ensure!(
        (1..=MAX_EDITS).contains(&items.len())
            && items.iter().all(|v| {
                v.as_object().is_some_and(|o| o.len() == 2)
                    && v["old"].is_string()
                    && v["new"].is_string()
            }),
        "invalid replacements"
    );
    Ok(())
}

fn handle(version: &str) -> &str {
    &version[..version.len().min(12)]
}

// Keep the original result in the object cache and audit log. A read only
// authorizes calls in a later reply, after its result reached the model.
pub fn visible(name: &str, out: &Value, pending: &mut Reads) -> Option<String> {
    if !matches!(name, "read_range" | "apply_patch" | "write_file") {
        return None;
    }
    let version = out["version"].as_str()?;
    let mut shown = out.clone();
    if name == "read_range" {
        if shown.get("note").is_some() {
            shown["note"] = json!("Existing empty file. Use write_file with the full content.");
        }
    } else {
        shown["note"] = json!("Before editing this file again, call read_range on it.");
    }
    shown["version"] = json!(handle(version));
    let content = shown.to_string();
    if name == "read_range" {
        pending.insert(
            out["path"].as_str()?.into(),
            Read {
                version: version.into(),
                complete: (out["start"] == 1 && out["truncated"] == false).then(|| content.clone()),
            },
        );
    }
    Some(content)
}

pub(super) fn execute(
    obj: &Objects,
    s: &mut State,
    reads: &Reads,
    name: &str,
    a: &Value,
) -> Result<Value> {
    let path = a["path"].as_str().context("missing path")?;
    Objects::check_destination(&s.tree, path)?;
    ensure!(
        !s.omitted.iter().any(|p| p == path),
        "path denied: omitted from snapshot"
    );
    let id = s.tree.get(path);
    let current = id.map_or("new", String::as_str);
    let text = id.map(|id| obj.text(id)).transpose()?.unwrap_or_default();
    let read = reads.get(path);
    let conflict = read.map(|r| &r.version) != id
        || a["version"]
            .as_str()
            .is_some_and(|v| v != handle(current) && v != current);
    let result = if name == "write_file" {
        if conflict {
            return Ok(json!({"error":"version conflict, read again","current":handle(current)}));
        }
        if text.len() > SMALL {
            return Ok(
                json!({"error":"invalid write: 16 KiB limit, use apply_patch","current":handle(current)}),
            );
        }
        // Automatic fitting may have shortened or removed the read before
        // the next request. Require the complete view in this turn's prompt.
        if id.is_some()
            && !read
                .and_then(|r| r.complete.as_deref())
                .is_some_and(|content| {
                    s.messages
                        .iter()
                        .rev()
                        .take_while(|m| m["role"] != "user")
                        .any(|m| m["name"] == "read_range" && m["content"] == content)
                })
        {
            return Ok(
                json!({"error":"write_file requires a complete, untruncated read_range. Use apply_patch for partial reads."}),
            );
        }
        a["content"].as_str().context("missing content")?.to_owned()
    } else {
        let changes = a["replacements"]
            .as_array()
            .map_or(std::slice::from_ref(a), Vec::as_slice);
        match replace(&text, changes, conflict, id.is_none()) {
            Ok(value) => value,
            Err(mut details) => {
                details["current"] = json!(handle(current));
                return Ok(details);
            }
        }
    };
    let version = obj.store_edit(&mut s.tree, path, result)?;
    Ok(json!({"version":version,"snapshot":fingerprint(&s.tree)}))
}

fn replace(text: &str, changes: &[Value], conflict: bool, create: bool) -> Result<String, Value> {
    let mut ranges = Vec::new();
    for (i, change) in changes.iter().enumerate() {
        let old = change["old"].as_str().unwrap();
        let new = change["new"].as_str().unwrap();
        let (at, count) = occurrences(text, old);
        let error = if conflict {
            "version conflict, read again"
        } else if create && !old.is_empty() {
            "new file needs empty old"
        } else if count != 1 {
            "old must match exactly once"
        } else if ranges
            .iter()
            .any(|&(start, end, _)| at == start || (at < end && at + old.len() > start))
        {
            "invalid replacements: overlap"
        } else {
            ranges.push((at, at + old.len(), new));
            continue;
        };
        let mut details = json!({"error":error,"replacement":i+1,"matches":count});
        if count == 0 {
            details["nearest"] = nearest(text, old);
        }
        return Err(details);
    }
    ranges.sort_unstable_by_key(|r| r.0);
    let mut result = String::new();
    let mut cursor = 0;
    for (start, end, new) in ranges {
        result.push_str(&text[cursor..start]);
        result.push_str(new);
        cursor = end;
    }
    result.push_str(&text[cursor..]);
    Ok(result)
}

// Include overlapping matches ("aa" occurs twice in "aaa"). The prefix
// table keeps counting linear even for long repeated strings.
fn occurrences(text: &str, old: &str) -> (usize, usize) {
    if old.is_empty() || old.len() > text.len() {
        return (0, usize::from(text.is_empty() && old.is_empty()));
    }
    let pattern = old.as_bytes();
    let mut prefix = vec![0; pattern.len()];
    let advance = |mut n: usize, b: u8, prefix: &[usize]| {
        while n > 0 && b != pattern[n] {
            n = prefix[n - 1];
        }
        n + usize::from(b == pattern[n])
    };
    for i in 1..pattern.len() {
        prefix[i] = advance(prefix[i - 1], pattern[i], &prefix);
    }
    let (mut n, mut at, mut count) = (0, 0, 0);
    for (i, b) in text.bytes().enumerate() {
        n = advance(n, b, &prefix);
        if n == pattern.len() {
            count += 1;
            at = i + 1 - n;
            n = prefix[n - 1];
        }
    }
    (at, count)
}

// Rank by overlap of normalized character pairs with the first nonblank
// line. Hints are bounded and never feed the exact matcher.
fn nearest(text: &str, old: &str) -> Value {
    use std::collections::BTreeSet;
    let normalize = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let pairs = |s: &str| s.chars().zip(s.chars().skip(1)).collect::<BTreeSet<_>>();
    let target = normalize(old.lines().find(|l| !l.trim().is_empty()).unwrap_or(""));
    let expected = pairs(&target);
    let mut best = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let normalized = normalize(line);
        let found = pairs(&normalized);
        let score = if normalized == target {
            1001
        } else {
            2000 * found.intersection(&expected).count() / (expected.len() + found.len()).max(1)
        };
        best.push((std::cmp::Reverse(score), i + 1, line));
        best.sort_unstable();
        best.truncate(3);
    }
    Value::Array(
        best.into_iter()
            .map(|(_, i, line)| json!({"line":i,"text":&line[..line.floor_char_boundary(240)]}))
            .collect(),
    )
}
