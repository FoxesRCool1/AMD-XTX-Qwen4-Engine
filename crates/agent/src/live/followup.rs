//! Live follow-ups are model instructions. This check improves the receipt
//! for explicit requests. It grants no authority, regardless of phrasing.
use super::*;

// A live command specifies when to act, not what an unresolved option
// means. Ask for the actual instruction. Never search Side text for it.
pub(super) fn reference(text: &str) -> bool {
    let lower = text.to_lowercase();
    let mut words = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty());
    let Some(verb) = words.find(|w| !matches!(*w, "please" | "bitte" | "correction" | "korrektur"))
    else {
        return false;
    };
    if !matches!(
        verb,
        "use"
            | "take"
            | "do"
            | "apply"
            | "choose"
            | "implement"
            | "mach"
            | "nimm"
            | "verwende"
            | "nutze"
            | "wähle"
            | "übernimm"
            | "implementiere"
    ) {
        return false;
    }
    let rest: Vec<_> = words
        .filter(|w| {
            !matches!(
                *w,
                "please" | "bitte" | "instead" | "stattdessen" | "only" | "nur"
            )
        })
        .collect();
    let rest = rest.strip_prefix(&["ab", "jetzt"]).unwrap_or(&rest);
    let rest = match rest {
        ["the" | "die" | "den" | "der", tail @ ..] => tail,
        _ => rest,
    };
    let option = |w: &str| {
        matches!(
            w,
            "option" | "alternative" | "variante" | "vorschlag" | "suggestion" | "recommendation"
        )
    };
    let ordinal = |w: &str| {
        matches!(
            w,
            "first" | "second" | "third" | "last" | "erste" | "zweite" | "dritte" | "letzte"
        )
    };
    match rest {
        ["it" | "this" | "that" | "das" | "es" | "diese" | "diesen"] => true,
        [w] => option(w) || ordinal(w),
        [a, b] => {
            option(a)
                || ((ordinal(a) || matches!(*a, "this" | "that")) && (option(b) || *b == "one"))
        }
        _ => false,
    }
}

pub(super) const CLARIFY: &str =
    "Specify the instruction directly. Side references are unavailable. No step saved.";

pub(super) fn check(text: &str, discussed: bool, has_check: bool) -> Result<()> {
    let text = text.trim();
    ensure!(
        !text.is_empty()
            && !chat::command_line(text)
            && !text.contains(['\n', '\r', '`', '"', '“', '„'])
            && !text.starts_with(['>', '\'', '‘', '{', '[']),
        "Expected one plain instruction. No step saved."
    );
    ensure!(!discussed || !reference(text), CLARIFY);
    let lower = text.to_lowercase().replace(". ", "; ");
    let tokens = words(&lower);
    let intent = intent::classify(text);
    if !has_check && (matches!(intent, Some(intent::Intent::Rerun)) || check_request(&tokens)) {
        bail!("A check requires --check. No step saved.")
    }
    if matches!(
        intent,
        Some(intent::Intent::Configure(_) | intent::Intent::Swarm)
    ) {
        bail!("Use a separate command for this action. No step saved.")
    }
    ensure!(
        !conditional(&tokens),
        "Conditional follow-ups and automatic repair are unavailable. No step saved."
    );
    // Do not let a negation in one clause hide an action in the next.
    // Keep dotted versions like v1.2 together.
    for part in lower.split([';', ',', '!', '?', ':', '&', '|']) {
        for clause in words(part).split(|w| {
            contains(
                "and und then dann danach also but aber anschließend afterwards",
                w,
            )
        }) {
            for (i, &word) in clause.iter().enumerate() {
                if contains(
                    "explain describe document erkläre beschreibe dokumentiere inspect review summarize analysiere prüfe zeige",
                    word,
                ) || contains("never not don't nicht kein ohne without", word)
                {
                    break;
                }
                if action(&clause[..i], word, &clause[i + 1..]) {
                    bail!("Git actions and releases are unavailable here. No step saved.");
                }
            }
        }
    }
    Ok(())
}

fn words(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|s| !s.is_empty())
        .collect()
}

fn contains(list: &str, word: &str) -> bool {
    list.split_ascii_whitespace().any(|item| item == word)
}

fn check_request(tokens: &[&str]) -> bool {
    let request = tokens
        .strip_prefix(&["please"])
        .or_else(|| tokens.strip_prefix(&["bitte"]))
        .unwrap_or(tokens);
    matches!(
        request,
        [
            "run" | "rerun",
            "the",
            "tests" | "checks" | "test" | "check",
            ..
        ] | ["run" | "rerun", "tests" | "checks" | "check", ..]
            | ["test" | "check", "again"]
            | ["teste" | "testen", "nochmal" | "erneut", ..]
            | ["tests", "ausführen" | "starten"]
            | ["die", "tests", "ausführen" | "starten"]
            | ["lass", "die", "tests", "laufen", ..]
    )
}

// The current graph has only success edges. In particular QUEUE would
// otherwise execute an on-failure instruction even after success.
fn conditional(words: &[&str]) -> bool {
    let has = |list: &str| words.iter().any(|w| contains(list, w));
    let outcome = |word: &str| {
        contains(
            "fail fails failed failure failures error errors red timeout breaks broken fehler fehlschlag fehlerfall fehlschlägt fehlschlagen scheitert scheitern rot",
            word,
        ) || contains(
            "pass passes passed success successful succeeds green erfolg erfolgreich grün bestehen besteht",
            word,
        )
    };
    let branch = words.iter().enumerate().any(|(i, prefix)| {
        if !contains("on upon after bei im nach", prefix) {
            return false;
        }
        let mut tail = words[i + 1..].iter().copied();
        let first = tail.find(|w| !contains("a an the test tests einem dem einer", w));
        first.is_some_and(outcome)
    });
    branch
        || has("otherwise andernfalls sonst onfailure onsuccess")
        || (has("if when unless wenn falls sobald")
            && (words.iter().any(|w| outcome(w))
                || has("retry repair fix repariere reparieren wiederholen")))
        || (has("auto automatic automatically automatisch automatische once einmal")
            && has("repair reparieren repariere reparatur retry wiederholen autofix"))
}

// Match direct requests, not every mention of a Git term. For example,
// "Tag" is also a day in German and --release is a common build option.
fn action(before: &[&str], word: &str, after: &[&str]) -> bool {
    if word == "gh" && matches!(after, ["release" | "pr" | "repo", ..]) {
        return true;
    }
    if word == "git" {
        // Only read-only requests are meaningful in this build. Unknown
        // commands, aliases and global options cannot imply permission.
        return !matches!(
            after,
            [] | ["status" | "diff" | "log" | "show" | "help" | "version", ..]
        );
    }
    if contains(
        "publish veröffentliche veröffentlichen publiziere publizieren",
        word,
    ) {
        return before.is_empty()
            || before
                .iter()
                .chain(after)
                .any(|w| contains("release tag branch commit changes änderungen", w));
    }
    let german = contains(
        "pushe pushen committe committen mergen tagge taggen releasen hochpushen",
        word,
    );
    if !german && !matches!(word, "push" | "commit" | "merge" | "tag" | "release") {
        return false;
    }
    if matches!(after, ["nicht" | "nothing", ..]) {
        return false;
    }
    if german || before.ends_with(&["git"]) {
        return true;
    }
    let object = after.strip_prefix(&["the"]).unwrap_or(after);
    let nearby = &object[..object.len().min(4)];
    if matches!(
        (word, object),
        (
            "commit",
            [
                "message"
                    | "messages"
                    | "nachricht"
                    | "transaction"
                    | "id"
                    | "ids"
                    | "hash"
                    | "hashes",
                ..
            ]
        ) | ("merge", ["sort" | "conflicts" | "konflikte", ..])
            | (
                "release",
                [
                    "notes" | "build" | "profile" | "lock" | "memory" | "buffer" | "resources",
                    ..
                ]
            )
            | ("push", ["notifications" | "notification", ..])
    ) || (word == "merge"
        && nearby
            .iter()
            .any(|s| matches!(*s, "lists" | "arrays" | "files")))
        || (word == "push" && nearby.iter().any(|s| matches!(*s, "stack" | "queue")))
    {
        return false;
    }
    if matches!(word, "push" | "commit" | "merge")
        && (!after.is_empty()
            || before.iter().any(|w| {
                contains(
                    "please bitte now noch do perform run anschließend danach",
                    w,
                )
            }))
        && !before.ends_with(&["last"])
        && !before.ends_with(&["letzten"])
    {
        return true;
    }
    // English imperatives and common requests to create a commit/tag/release.
    let prefix = before
        .strip_prefix(&["please"])
        .or_else(|| before.strip_prefix(&["bitte"]))
        .unwrap_or(before);
    matches!(
        prefix,
        [] | ["can" | "could" | "would" | "will", "you"]
            | ["now" | "just" | "noch"]
            | ["can" | "could" | "would" | "will", "you", "please"]
    ) || matches!(
        prefix,
        [
            "create" | "make" | "do" | "mach" | "erstelle",
            "a" | "the" | "einen" | "ein"
        ]
    ) || matches!(prefix, ["create" | "make" | "erstelle"])
        || matches!(
            after,
            [.., "anlegen" | "erstellen" | "machen" | "veröffentlichen"]
        )
}

#[cfg(test)]
mod tests;
