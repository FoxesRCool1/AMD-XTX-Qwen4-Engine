//! Validate before projecting Messages blocks onto Qwen chat turns.
use super::*;
use std::collections::HashSet;

fn content(role: &str, value: &Value, path: &str) -> Result<(), ApiError> {
    if value.is_string() || (value.is_null() && matches!(role, "system" | "tool_result")) {
        return Ok(());
    }
    let parts = value
        .as_array()
        .ok_or_else(|| ApiError::bad(format!("{path}: expected text or blocks")))?;
    for (i, b) in parts.iter().enumerate() {
        let kind = str_of(b, "type");
        let valid = match (role, kind) {
            (_, "text") => b["text"].is_string(),
            ("assistant", "thinking") => b["thinking"].is_string(),
            ("assistant", "tool_use") => {
                !str_of(b, "id").is_empty()
                    && !str_of(b, "name").is_empty()
                    && b["input"].is_object()
            }
            ("user" | "tool_result", "image") => {
                let src = &b["source"];
                src["type"] == "base64"
                    && !str_of(src, "media_type").is_empty()
                    && !str_of(src, "data").is_empty()
            }
            ("user", "tool_result") => {
                content(
                    "tool_result",
                    &b["content"],
                    &format!("{path}[{i}].content"),
                )?;
                b.get("is_error").is_none_or(Value::is_boolean)
            }
            _ => false,
        };
        if !valid {
            return Err(ApiError::bad(format!(
                "{path}[{i}]: invalid or unsupported {role} block {kind:?}"
            )));
        }
    }
    Ok(())
}

pub(super) fn messages(system: &Value, list: &[Value]) -> Result<(), ApiError> {
    content("system", system, "system")?;
    let mut calls = HashSet::new();
    let mut results = HashSet::new();
    for (i, m) in list.iter().enumerate() {
        let role = str_of(m, "role");
        if !matches!(role, "assistant" | "user") {
            return Err(ApiError::bad(format!(
                "messages[{i}].role: expected user or assistant"
            )));
        }
        let path = format!("messages[{i}].content");
        content(role, &m["content"], &path)?;
        if role == "assistant" {
            calls.clear();
            results.clear();
        }
        for (j, b) in blocks(&m["content"]).iter().enumerate() {
            match str_of(b, "type") {
                "tool_use" if !calls.insert(str_of(b, "id")) => {
                    return Err(ApiError::bad(format!("{path}[{j}].id: duplicate call")));
                }
                "tool_result" => {
                    let id = str_of(b, "tool_use_id");
                    // Preserve partial histories with no visible calls. When IDs
                    // are available, do not attach results to a different tool.
                    if id.is_empty()
                        || (!calls.is_empty() && !calls.contains(id))
                        || !results.insert(id)
                    {
                        return Err(ApiError::bad(format!(
                            "{path}[{j}].tool_use_id: missing, unknown or duplicate call"
                        )));
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}
