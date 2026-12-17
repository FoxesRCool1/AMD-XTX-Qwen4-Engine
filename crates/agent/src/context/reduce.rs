//! Candidate edits are deterministic and stay in the original speaker's
//! role. Neither the system prompt nor the user's words are summarizable.
use super::*;

pub const ATTEMPTS: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    Trim,
    Recent(usize),
    Extract,
    KeepLatest,
    Minimum,
}

pub const PASSES: [Pass; 4] = [Pass::Trim, Pass::Extract, Pass::KeepLatest, Pass::Minimum];

// For a warm follow-up, try the smallest recent suffix likely to cover
// the deficit. As in the category report, bytes are only a rough guide.
// The rendered token count decides admission. Protect the latest answer.
pub fn recent(history: &[Value], deficit: usize) -> Pass {
    let mut needed = deficit.saturating_mul(4);
    let latest = history.iter().rposition(|m| m["role"] == "assistant");
    for (i, m) in history.iter().enumerate().rev() {
        if m["role"] == "user" || Some(i) == latest {
            continue;
        }
        let bytes = m["content"].as_str().unwrap_or_default().len();
        needed = needed.saturating_sub(bytes.saturating_sub(384));
        if needed == 0 {
            return Pass::Recent(i);
        }
    }
    Pass::Trim
}

pub struct Candidate {
    pub request: Value,
    pub messages: Vec<Value>,
    pub origins: Vec<Value>,
    pub removed: usize,
    pub excerpts: usize,
}

pub(super) fn decision(lower: &str) -> bool {
    [
        "decision",
        "decided",
        "choose ",
        "chose ",
        "chosen ",
        "selected ",
        "agreed ",
        "reject",
        "will use ",
        "entschied",
        "entscheidung",
        "gewählt",
        "verworfen",
        "vereinbart",
    ]
    .iter()
    .any(|key| lower.contains(key))
}

// Preserve explicit decisions, constraints and open steps as exact lines.
// This is an extractive rule. It cannot infer an unstated requirement.
pub(super) fn important(line: &str) -> bool {
    let lower = line.to_lowercase();
    decision(&lower)
        || [
            "must ",
            "do not ",
            "keep ",
            "next step",
            "remaining",
            "pending",
            "todo",
            "blocked",
            "open:",
            "[ ]",
            "beibehalten",
            "offen",
            "nächste",
            "ausstehend",
            "muss ",
        ]
        .iter()
        .any(|key| lower.contains(key))
}

fn extract(text: &str, minimum: bool) -> String {
    if text.len() <= 384 {
        // A short failure report keeps an old request from looking like
        // unfinished work once its read-only tool group has been archived.
        let lower = text.to_lowercase();
        if !minimum
            || ["failed", "error:", "fehlgeschlagen", "fehler:"]
                .iter()
                .any(|key| lower.contains(key))
        {
            return text.to_owned();
        }
    }
    let mut lines = Vec::new();
    let mut gap = false;
    for line in text.lines() {
        if important(line) {
            if gap {
                lines.push("[…]");
            }
            lines.push(line);
            gap = false;
        } else {
            gap = true;
        }
    }
    if !lines.is_empty() {
        if gap {
            lines.push("[…]");
        }
        let excerpt = lines.join("\n");
        if excerpt.len() < text.len() {
            return excerpt;
        }
        return text.to_owned();
    }
    if minimum {
        return String::new();
    }
    format!(
        "{}\n[…]\n{}",
        &text[..text.floor_char_boundary(144)],
        tail(text, 144)
    )
}

fn shorten_tool(message: &mut Value, limit: usize) -> Result<()> {
    let content = message["content"]
        .as_str()
        .context("missing tool content")?;
    if content.len() <= limit {
        return Ok(());
    }
    let mut result: Value = serde_json::from_str(content)?;
    let mut changed = false;
    for field in ["preview", "tail", "output", "error"] {
        if let Some(text) = result[field].as_str()
            && text.len() > limit
        {
            result[field] = json!(excerpt::shortened(text, limit));
            changed = true;
        }
    }
    if changed {
        result["truncated"] = json!(true);
        message["content"] = json!(result.to_string());
    }
    Ok(())
}

fn read_only(calls: &[Value]) -> bool {
    !calls.is_empty()
        && calls.iter().all(|c| {
            matches!(
                c["function"]["name"].as_str(),
                Some(
                    "read_range"
                        | "list_files"
                        | "search"
                        | "git_diff"
                        | "document_search"
                        | "document_read"
                        | "read"
                )
            )
        })
}

// Exact repetition within a group of reads can share one preview. Keep
// each call ID, artifact and position. Never deduplicate user text by value.
fn repeated_preview(
    message: &mut Value,
    seen: &mut std::collections::BTreeSet<String>,
) -> Result<()> {
    let text = message["content"].as_str().context("missing result")?;
    if text.len() < 144 {
        return Ok(());
    }
    let mut out: Value = serde_json::from_str(text)?;
    if let (Some(key), Some(preview)) = (out["artifact"].as_str(), out["preview"].as_str())
        && preview.len() > 144
        && key.len() == 64
        && key.bytes().all(|b| b.is_ascii_hexdigit())
        && !seen.insert(hash(serde_json::to_vec(&(key, preview))?))
    {
        out["preview"] = json!("[repeated preview, see previous identical artifact]");
        out["truncated"] = json!(true);
        message["content"] = json!(out.to_string());
    }
    Ok(())
}

impl Candidate {
    /// Each attempt starts from the original history. Indices in the expanded
    /// request differ by exactly one (the system prompt), including for media.
    pub fn build(s: &State, req: &Value, pass: Pass, force: bool) -> Result<Option<Self>> {
        let history = &s.messages;
        let expanded = req["messages"].as_array().context("missing messages")?;
        ensure!(
            expanded.len() == history.len() + 1,
            "history changed during compaction"
        );
        let mut messages = vec![];
        let mut rendered = vec![expanded[0].clone()];
        let mut origins = vec![];
        let mut removed = 0;
        let mut excerpts = 0;
        let mut old_origins = std::collections::BTreeMap::new();
        if let Some(items) = s.context["origins"].as_array() {
            for item in items {
                let i = item["index"].as_u64().context("missing excerpt index")? as usize;
                ensure!(i < history.len(), "invalid excerpt reference");
                old_origins.insert(i, item);
            }
        }
        let latest = history.iter().rposition(|m| m["role"] == "assistant");
        // Try shortening just the incoming result before changing an
        // earlier warm prefix. Manual compaction intentionally visits it.
        let fresh_only =
            !force && pass == Pass::Trim && history.last().is_some_and(|m| m["role"] == "tool");
        let limit = match pass {
            Pass::Trim => 768,
            Pass::Extract | Pass::Recent(_) => 384,
            Pass::KeepLatest | Pass::Minimum => 144,
        };
        let mut i = 0;
        while i < history.len() {
            let m = &history[i];
            if m["role"] == "user" {
                messages.push(m.clone());
                rendered.push(expanded[i + 1].clone());
                i += 1;
                continue;
            }
            let calls = m["tool_calls"].as_array().map_or(&[][..], Vec::as_slice);
            let end = i + 1 + calls.len();
            // The caller has validated every tool ID and result. The active
            // exchange stays whole, even if its output needs a shorter view.
            let active = end == history.len();
            let protected =
                (fresh_only && !active) || matches!(pass, Pass::Recent(from) if end <= from);
            let minimum = matches!(pass, Pass::KeepLatest | Pass::Minimum);
            let keep_latest = pass == Pass::KeepLatest && latest == Some(i);
            let mut answer = m.clone();
            let mut omit_tools = false;
            if !active && !protected && !keep_latest {
                let text = m["content"].as_str().unwrap_or_default();
                if pass != Pass::Trim && (latest != Some(i) || minimum || force) {
                    answer["content"] = json!(extract(text, minimum));
                }
                omit_tools =
                    (pass != Pass::Trim && read_only(calls)) || (minimum && !calls.is_empty());
                if omit_tools {
                    answer
                        .as_object_mut()
                        .context("assistant message")?
                        .remove("tool_calls");
                }
            }
            let mut group = vec![];
            if protected
                || answer["tool_calls"].is_array()
                || !answer["content"].as_str().unwrap_or_default().is_empty()
            {
                group.push(answer);
                if !omit_tools {
                    let mut previews = std::collections::BTreeSet::new();
                    for tool in &history[i + 1..end] {
                        let mut view = tool.clone();
                        if !protected {
                            repeated_preview(&mut view, &mut previews)?;
                            let optional =
                                matches!(view["name"].as_str(), Some("search" | "document_search"));
                            shorten_tool(&mut view, if optional { limit.min(384) } else { limit })?;
                        }
                        group.push(view);
                    }
                }
            } else {
                removed += 1;
            }
            for (offset, item) in group.into_iter().enumerate() {
                let index = i + offset;
                let changed = item != history[index];
                let prior = old_origins.get(&index);
                if changed || prior.is_some() {
                    let mut origin =
                        prior.map_or_else(|| json!({"original_index":index}), |o| (*o).clone());
                    origin["index"] = json!(messages.len());
                    origins.push(origin);
                    excerpts += usize::from(changed);
                }
                rendered.push(item.clone());
                messages.push(item);
            }
            i = end;
        }
        if removed == 0 && excerpts == 0 {
            return Ok(None);
        }
        let mut request = req.clone();
        request["messages"] = Value::Array(rendered);
        Ok(Some(Self {
            request,
            messages,
            origins,
            removed,
            excerpts,
        }))
    }
}
