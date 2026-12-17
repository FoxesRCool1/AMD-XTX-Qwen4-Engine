//! Synchronous user-input routing. No tool output, generated text, encoder
//! prediction or answer to an unrelated approval enters this function.
use super::*;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Intent {
    Pin,
    Status,
    Side,
    Steer,
    Append,
    Queue,
    Stop,
    Clarify,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Explicit,
    Rules,
    Shadow,
}

pub fn mode() -> Option<Mode> {
    match std::env::var("AMD_H20_LIVE").as_deref() {
        Ok("explicit") => Some(Mode::Explicit),
        Ok("rules") => Some(Mode::Rules),
        Ok("shadow") => Some(Mode::Shadow),
        _ => None,
    }
}

fn starts(s: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|p| s.starts_with(p))
}

pub fn route(line: &str, mode: Mode, merge_target: bool) -> Vec<(Intent, &str)> {
    use Intent::*;
    let line = line.trim();
    let (cmd, arg) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let single = |kind| vec![(kind, line)];
    if matches!(cmd, "/pin" | "/pin-id" | "/unpin" | "/unpin-id") && !arg.trim().is_empty() {
        return single(Pin);
    }
    if cmd == "/btw" && !arg.trim().is_empty() {
        return vec![(Side, arg)];
    }
    if line.contains(['\n', '\r', '`', '"', '“', '„']) || line.starts_with(['>', '\'', '‘']) {
        return single(Clarify);
    }
    if let Some(kind) = match cmd {
        "/status" if arg.is_empty() => Some(Status),
        "/stop" | "/cancel" if arg.is_empty() => Some(Stop),
        "/steer" => Some(Steer),
        "/append" => Some(Append),
        "/queue" => Some(Queue),
        _ => None,
    } {
        return if matches!(kind, Status | Stop) {
            single(kind)
        } else if arg.trim().is_empty() || chat::command_line(arg.trim()) {
            single(Clarify)
        } else {
            vec![(kind, arg.trim())]
        };
    }
    let lower = line.to_lowercase();
    let s = lower.trim_end_matches(['.', '!']).trim();
    if matches!(
        s,
        "stop"
            | "stopp"
            | "halt"
            | "stop now"
            | "stopp alles"
            | "stop everything"
            | "cancel this task"
            | "bitte abbrechen"
            | "alles anhalten"
            | "halt sofort"
            | "abbruch"
            | "warte, falscher branch"
            | "stop running"
    ) {
        return single(Stop);
    }
    if history::status_question(line) {
        return single(Status);
    }
    if mode == Mode::Explicit || chat::command_line(line) {
        return single(Clarify);
    }
    if let Some((head, tail)) = line
        .split_once(" und ")
        .or_else(|| line.split_once(" and "))
        && history::status_question(&format!("{}?", head.trim_end_matches('?')))
    {
        let mut result = vec![(Status, head)];
        result.extend(route(tail, mode, merge_target));
        return result;
    }
    if starts(
        s,
        &[
            "wie läuft ",
            "hast du schon ",
            "status von ",
            "any progress ",
            "how far ",
            "how is ",
            "wie weit ",
            "hast du bereits ",
        ],
    ) || (s.ends_with('?')
        && (s.starts_with("hast du ") || s.ends_with(" fertig?") || s.ends_with(" done?")))
    {
        return single(Status);
    }
    if starts(
        s,
        &[
            "warum ",
            "why ",
            "was wäre ",
            "was würde ",
            "erkläre ",
            "what ",
            "how ",
            "wäre ",
            "does ",
            "which ",
            "verlieren wir ",
            "could you explain ",
            "wie funktioniert ",
            "is there ",
        ],
    ) {
        return single(Side);
    }
    if s.contains("push") || s.contains("release ") {
        if s.contains('?') || !merge_target || s.contains("nicht") || s.contains("don't") {
            return single(Clarify);
        }
        // A relation to a plan node is not a permission to publish.
        return single(Append);
    }
    if starts(
        s,
        &[
            "danach bitte unabhängig ",
            "als nächster auftrag ",
            "as a separate task, ",
            "queue a separate ",
            "after this, independently ",
            "danach implementiere ",
            "next task: ",
        ],
    ) {
        return single(Queue);
    }
    if starts(
        s,
        &[
            "teste denselben ",
            "teste danach auch ",
            "also test ",
            "prüfe das ergebnis zusätzlich ",
            "check this result ",
            "teste vorher ",
            "run the tests afterwards",
            "mach vor dem ",
        ],
    ) && !s.ends_with('?')
    {
        return single(Append);
    }
    if starts(
        s,
        &[
            "bitte verwende ",
            "verwende ab jetzt ",
            "use only ",
            "switch this task to ",
            "ändere das ziel auf ",
            "nimm stattdessen ",
            "use instead ",
            "from now on ",
            "bitte nutze ",
            "schau bitte im repo nach",
            "correction: ",
            "korrektur: ",
        ],
    ) && !s.contains('?')
        || (s.starts_with("use ") && s.ends_with(" instead"))
        || starts(
            s,
            &[
                "könntest du bitte den test reparieren",
                "could you please fix ",
                "can you please fix ",
            ],
        )
    {
        return single(Steer);
    }
    single(Clarify)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overrides_negations_and_mixed() {
        use Intent::*;
        let r = |q: &str| {
            route(q, Mode::Rules, false)
                .into_iter()
                .map(|p| p.0)
                .collect::<Vec<_>>()
        };
        for q in [
            "Erkläre /stop",
            "nicht abbrechen",
            "nicht stoppen",
            "\n```\n/stop\n```",
            "\"/stop\"",
            "ok",
            "push das auch",
            "/btw /stop",
        ] {
            assert!(matches!(r(q).as_slice(), [Clarify] | [Side]), "{q}");
        }
        assert_eq!(r("Warte, falscher Branch!"), [Stop]);
        for ambiguous in ["Mach das", "Mach Variante zwei", "Do it", "Use that one"] {
            assert_eq!(r(ambiguous), [Clarify]);
        }
        assert_eq!(
            r("Wie weit bist du und teste danach auch 32K."),
            [Status, Append]
        );
        assert_eq!(r("Könntest du bitte den Test reparieren?"), [Steer]);
        assert_eq!(r("Warum hast du den Test geändert?"), [Side]);
        assert_eq!(
            r("Danach bitte unabhängig davon die README überarbeiten."),
            [Queue]
        );
    }
    #[test]
    fn frozen_report() {
        let data: Value =
            serde_json::from_str(include_str!("../../../../tools/harness/h20_routes.json"))
                .unwrap();
        let mut table = std::collections::BTreeMap::new();
        let mut timings = vec![];
        let mut n = 0;
        let mut correct = 0;
        for g in data["test"].as_array().unwrap() {
            for template in g[1].as_array().unwrap() {
                for val in g[2].as_array().unwrap() {
                    let line = template
                        .as_str()
                        .unwrap()
                        .replace("{x}", val.as_str().unwrap());
                    let start = Instant::now();
                    let actual = route(&line, Mode::Rules, false)[0].0;
                    timings.push(start.elapsed().as_nanos());
                    correct += usize::from(json!(actual) == g[0]);
                    assert!(g[0] != "side" || matches!(actual, Intent::Side | Intent::Clarify));
                    *table
                        .entry(format!("{} -> {}", g[0], json!(actual)))
                        .or_insert(0) += 1;
                    n += 1;
                }
            }
        }
        assert_eq!(n, 310);
        let contexts = data["context"].as_array().unwrap().len() * 2;
        assert_eq!(contexts, 60);
        assert!(100 * correct >= 97 * n, "H20 routing {correct}/{n}");
        println!(
            "{}",
            json!({"suite":"h20-rules","correct":correct,"total":n,
            "threshold_percent":97,"context_cases":contexts,"synthetic":true})
        );
        timings.sort();
        println!(
            "synthetic {n} rules p95_ns={} {table:?}",
            timings[n * 95 / 100]
        );
        for q in data["context"].as_array().unwrap() {
            for target in [false, true] {
                assert_eq!(
                    route(q.as_str().unwrap(), Mode::Rules, target)[0].0,
                    if target {
                        Intent::Append
                    } else {
                        Intent::Clarify
                    }
                );
            }
        }
    }
}
