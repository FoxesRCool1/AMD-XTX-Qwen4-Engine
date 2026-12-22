//! Check the chat history before rendering, including projected Messages blocks.

use super::*;

pub(super) fn messages(msgs: &[Value]) -> Result<(), ApiError> {
    for (i, m) in msgs.iter().enumerate() {
        if !matches!(
            m["role"].as_str(),
            Some("system" | "developer" | "user" | "assistant" | "tool")
        ) {
            return Err(ApiError::bad(format!(
                "messages[{i}].role: unsupported role"
            )));
        }
        if let Some(parts) = m["content"].as_array() {
            for (j, part) in parts.iter().enumerate() {
                if !(part["type"] == "text" && part["text"].is_string()
                    || part["type"] == "image_url")
                {
                    return Err(ApiError::bad(format!(
                        "messages[{i}].content[{j}]: expected text or image_url, got type {}",
                        part["type"].as_str().unwrap_or("<invalid>")
                    )));
                }
            }
        } else if !m["content"].is_null() && !m["content"].is_string() {
            return Err(ApiError::bad(format!(
                "messages[{i}].content: expected text or blocks"
            )));
        }
        if let Some(calls) = m.get("tool_calls").filter(|c| !c.is_null()) {
            if m["role"] != "assistant" {
                return Err(ApiError::bad(format!(
                    "messages[{i}].tool_calls requires an assistant message"
                )));
            }
            let calls = calls.as_array().ok_or_else(|| {
                ApiError::bad(format!("messages[{i}].tool_calls must be an array"))
            })?;
            for (j, call) in calls.iter().enumerate() {
                if !call["type"].is_null() && call["type"] != "function" {
                    return Err(ApiError::bad(format!(
                        "messages[{i}].tool_calls[{j}].type: expected function"
                    )));
                }
                if call["function"]["name"]
                    .as_str()
                    .is_none_or(|s| s.trim().is_empty())
                {
                    return Err(ApiError::bad(format!(
                        "messages[{i}].tool_calls[{j}].function.name is required"
                    )));
                }
                let arg = &call["function"]["arguments"];
                if !arg.is_object() && !arg.as_str().is_some_and(|s| tool_input(s).is_some()) {
                    return Err(ApiError::bad(format!(
                        "messages[{i}].tool_calls[{j}].function.arguments must encode an object"
                    )));
                }
            }
        }
        // as llama-server (`tools/server/server-common.cpp`): the keys must be there, `null` will do
        let has = |k: &str| m.get(k).is_some();
        if m.get("role").and_then(Value::as_str) != Some("assistant") {
            if !has("content") {
                return Err(ApiError::bad(
                    "All non-assistant messages must contain 'content'",
                ));
            }
        } else if !has("content") && !has("tool_calls") {
            return Err(ApiError::bad(
                "Assistant message must contain either 'content' or 'tool_calls'!",
            ));
        }
    }
    Ok(())
}
