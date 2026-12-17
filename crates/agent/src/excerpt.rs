//! Bounded UTF-8 views of tool output. The artifact remains the source of truth.
use super::tail;

const GAP: &str = "\n[…]\n";
const CHECK: usize = 2048;
pub const PREVIEW: usize = 4096;

fn diagnostic(text: &str) -> Option<usize> {
    let mut offset = 0;
    let mut fallback = None;
    for line in text.split_inclusive('\n') {
        let lower = line.to_ascii_lowercase();
        let s = lower.trim_start();
        if s.starts_with("fail:")
            || s.starts_with("not ok ")
            || s.starts_with("error[")
            || ["error:", "exception:", "assertion", "panic:", "panicked at"]
                .iter()
                .any(|key| s.contains(key))
        {
            return Some(offset);
        }
        if fallback.is_none()
            && [
                "error",
                "failed",
                "exception",
                "assert",
                "panic",
                "traceback",
            ]
            .iter()
            .any(|key| s.contains(key))
        {
            fallback = Some(offset);
        }
        offset += line.len();
    }
    fallback
}

// Keep the end of a test report intact when it already contains the
// diagnostic. Otherwise include the failure site as well as the outcome.
pub fn check(text: &str) -> String {
    let end = tail(text, CHECK);
    if end.len() < text.len()
        && let Some(at) = diagnostic(text)
        && at < text.len() - end.len()
    {
        return around(text, CHECK, at);
    }
    end.to_owned()
}

// Preserve the original order. Include the gaps in the byte budget, even
// for the 144-byte view used by the last compaction pass.
fn around(text: &str, limit: usize, at: usize) -> String {
    let available = limit - 2 * GAP.len();
    let edge = available / 4;
    let middle = available - 2 * edge;
    if at < edge {
        let n = limit - GAP.len() - edge;
        return format!(
            "{}{GAP}{}",
            &text[..text.floor_char_boundary(n)],
            tail(text, edge)
        );
    }
    if at >= text.len() - edge {
        return format!(
            "{}{GAP}{}",
            &text[..text.floor_char_boundary(edge)],
            tail(text, limit - GAP.len() - edge)
        );
    }
    // Leave room just before the error for a file name or stack frame.
    let start = at
        .saturating_sub(edge / 2)
        .clamp(edge, text.len() - edge - middle);
    let detail = &text[text.ceil_char_boundary(start)..text.floor_char_boundary(start + middle)];
    format!(
        "{}{GAP}{detail}{GAP}{}",
        &text[..text.floor_char_boundary(edge)],
        tail(text, edge)
    )
}

pub fn shortened(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    if let Some(at) = diagnostic(text) {
        return around(text, limit, at);
    }
    edges(text, limit)
}

// Prefer complete paths, hits and diff lines. Still bound a single huge line.
pub fn edges(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let n = (limit - GAP.len()) / 2;
    let head = &text[..text.floor_char_boundary(n)];
    let end = tail(text, limit - GAP.len() - n);
    let head = head.rsplit_once('\n').map_or(head, |(lines, _)| lines);
    let end = end
        .split_once('\n')
        .filter(|(_, lines)| !lines.is_empty())
        .map_or(end, |(_, lines)| lines);
    format!("{head}{GAP}{end}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_survives_projection_and_further_compaction() {
        let log = format!(
            "{}\nsrc/x.rs:12: error: expected 712\n{}\nFAILED\n",
            "前".repeat(900),
            "後".repeat(1100)
        );
        let view = check(&log);
        assert!(view.len() <= CHECK);
        assert!(view.contains("src/x.rs:12: error: expected 712"));
        assert!(view.ends_with("FAILED\n"));
        for limit in [144, 384, 768] {
            let short = shortened(&view, limit);
            assert!(short.len() <= limit);
            assert!(short.contains("expected 712"));
            assert!(short.ends_with("FAILED\n"));
        }
    }

    #[test]
    fn keep_short_output_and_an_already_visible_failure() {
        for log in [
            "ok\n".to_string(),
            format!("{}\nAssertionError: x\n", "☃".repeat(1000)),
        ] {
            assert_eq!(check(&log), tail(&log, CHECK));
        }
    }
}
