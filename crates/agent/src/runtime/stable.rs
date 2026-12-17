//! Optional model projection. Raw events, object IDs and verification stay intact.
use super::*;

pub(super) fn content(
    obj: &workspace::Objects,
    name: &str,
    remote: bool,
    out: &Value,
) -> Result<String> {
    if !remote && name != "run_check" {
        return Ok(out.to_string());
    }
    let mut visible = out.clone();
    let map = visible.as_object_mut().context("expected a tool result")?;
    if remote {
        // Pipe IDs route responses and can encode wall time. Leave the actual
        // command output untouched, including any clock values in user files.
        for key in [
            "id",
            "source",
            "finished",
            "started",
            "seconds",
            "duration_ms",
            "elapsed_ms",
            "timings",
        ] {
            map.remove(key);
        }
    } else {
        for key in ["finished", "duration_ms", "run", "source", "artifact"] {
            map.remove(key);
        }
        if map.contains_key("tail") {
            map.insert("tail".into(), check_tail(obj, out)?);
        }
    }
    Ok(visible.to_string())
}

pub(crate) fn check_tail(obj: &workspace::Objects, check: &Value) -> Result<Value> {
    // Normalize before truncation. A change in the width of a duration
    // must not change the first diagnostic character in the excerpt.
    let Some(id) = check["artifact"].as_str() else {
        return Ok(check["tail"].clone());
    };
    let bytes = obj.get(id)?;
    let raw = String::from_utf8_lossy(&bytes);
    Ok(json!(excerpt::check(&normalize(&raw))))
}

fn decimal(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit() || b == b'.')
}

// Only recognized test-runner timing fields are presentation metadata.
fn normalize(log: &str) -> String {
    let mut text = String::new();
    for raw in log.split_inclusive('\n') {
        let line = raw.trim_end();
        if let Some((head, seconds)) = line.split_once(" in ")
            && let Some(n) = head
                .strip_prefix("Ran ")
                .and_then(|s| s.strip_suffix(" test").or_else(|| s.strip_suffix(" tests")))
            && n.parse::<u64>().is_ok()
            && seconds.strip_suffix('s').is_some_and(decimal)
        {
            text.push_str(head);
        } else if let Some(duration) = line
            .trim_start()
            .strip_prefix("duration_ms: ")
            .or_else(|| line.strip_prefix("# duration_ms "))
            .or_else(|| line.strip_prefix("ℹ duration_ms "))
            && decimal(duration)
        {
            continue;
        } else if let Some((summary, duration)) = line.rsplit_once(" (")
            && summary.trim_start().starts_with(['✔', '✖', '﹣', 'ℹ', '▶'])
            && duration.strip_suffix("ms)").is_some_and(decimal)
        {
            text.push_str(summary);
        } else {
            text.push_str(raw);
            continue;
        }
        if raw.ends_with('\n') {
            text.push('\n');
        }
    }
    text
}

#[test]
fn keep_diagnostics_and_user_values() {
    let raw = "duration_ms = 25\nRan 1 test in 0.125s\nRan 2 tests in 10.321s\nOK\n";
    assert_eq!(
        normalize(raw),
        "duration_ms = 25\nRan 1 test\nRan 2 tests\nOK\n"
    );
    let tap = "ok 1 - case\n  duration_ms: 2.4\n# duration_ms 45\n✔ case (100.3ms)\n";
    assert_eq!(normalize(tap), "ok 1 - case\n✔ case\n");
    assert_eq!(
        normalize("Expected 0.125s\nRan 1 test in 2s more"),
        "Expected 0.125s\nRan 1 test in 2s more"
    );
}
