//! Results on stdout.
use super::*;

pub(super) fn incomplete(data: &Value) -> Option<String> {
    let status = data.get("status").unwrap_or(data);
    status["ending"]
        .as_str()
        .or_else(|| {
            data["live"]["outcome"]
                .as_str()
                .filter(|s| *s != "completed")
        })
        .map(|end| format!("Turn incomplete · {}", ui::clean(end)))
}

/// Writes a result. What it reports is already saved, so a full disk or a reader that has gone is an error
/// like any other.
pub(crate) fn say(text: impl std::fmt::Display) -> Result<()> {
    put(format_args!("{text}\n"))
}
/// The same without a line end.
pub(crate) fn put(text: impl std::fmt::Display) -> Result<()> {
    use std::io::Write;
    write!(std::io::stdout(), "{text}").context("cannot write the output")
}

mod vram;
pub(super) use vram::owners;

pub(super) fn human(command: &str, data: &Value) -> Result<()> {
    if let Some(note) = incomplete(data) {
        say(note)?;
    }
    if let Some(text) = data["answer"].as_str() {
        say(ui::clean(text))?
    }
    if let Some(review) = data.get("control_review") {
        say(serde_json::to_string_pretty(review)?)?;
    }
    if let Some(error) = data["control_review_error"].as_str() {
        eprintln!("Settings review failed · {}", ui::clean(error));
    }
    if let Some(diff) = data["diff"].as_str() {
        if command != "diff" || std::io::IsTerminal::is_terminal(&std::io::stdout()) {
            put(ui::clean(diff))?;
        } else {
            put(diff)?;
        }
        if let Some(command) = data["pick"].as_str() {
            say(format!(
                "Check and import into this isolated branch with {command}"
            ))?;
        }
    }
    if data.get("diff").is_none() || data.get("status").is_some() {
        say(serde_json::to_string_pretty(
            data.get("status").unwrap_or(data),
        )?)?;
    }
    Ok(())
}
