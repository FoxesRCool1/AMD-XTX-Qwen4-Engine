//! Reproducible tokens for names and short German or English requests.
/// Function words of both languages, taken as a list and not tuned on any request.
const STOP: &[&str] = &[
    "the",
    "a",
    "an",
    "of",
    "to",
    "in",
    "on",
    "for",
    "and",
    "or",
    "is",
    "are",
    "be",
    "with",
    "this",
    "that",
    "these",
    "those",
    "it",
    "its",
    "my",
    "me",
    "i",
    "you",
    "he",
    "she",
    "we",
    "they",
    "us",
    "our",
    "your",
    "their",
    "please",
    "can",
    "could",
    "would",
    "should",
    "will",
    "shall",
    "may",
    "might",
    "must",
    "do",
    "does",
    "did",
    "done",
    "has",
    "have",
    "had",
    "was",
    "were",
    "been",
    "being",
    "from",
    "by",
    "at",
    "as",
    "into",
    "about",
    "what",
    "which",
    "who",
    "whom",
    "whose",
    "when",
    "where",
    "why",
    "how",
    "there",
    "here",
    "then",
    "than",
    "so",
    "if",
    "but",
    "not",
    "no",
    "yes",
    "just",
    "also",
    "only",
    "very",
    "much",
    "many",
    "more",
    "most",
    "some",
    "any",
    "all",
    "each",
    "out",
    "up",
    "down",
    "off",
    "over",
    "again",
    "now",
    "right",
    "der",
    "die",
    "das",
    "den",
    "dem",
    "des",
    "ein",
    "eine",
    "einen",
    "einem",
    "einer",
    "eines",
    "und",
    "oder",
    "aber",
    "ist",
    "sind",
    "war",
    "waren",
    "wird",
    "werden",
    "wurde",
    "wurden",
    "worden",
    "sein",
    "bin",
    "bist",
    "hat",
    "habe",
    "haben",
    "hast",
    "hatte",
    "hatten",
    "kann",
    "kannst",
    "können",
    "könnte",
    "soll",
    "sollen",
    "sollte",
    "muss",
    "müssen",
    "darf",
    "wollen",
    "möchte",
    "mag",
    "im",
    "am",
    "zu",
    "zum",
    "zur",
    "mit",
    "von",
    "vom",
    "für",
    "auf",
    "aus",
    "bei",
    "nach",
    "über",
    "unter",
    "vor",
    "seit",
    "bis",
    "durch",
    "um",
    "ohne",
    "gegen",
    "mir",
    "mich",
    "ich",
    "du",
    "er",
    "sie",
    "es",
    "wir",
    "uns",
    "ihr",
    "euch",
    "dir",
    "dich",
    "ihm",
    "ihn",
    "ihnen",
    "mein",
    "meine",
    "dein",
    "deine",
    "unser",
    "unsere",
    "unseren",
    "euer",
    "ihre",
    "seine",
    "bitte",
    "mal",
    "sich",
    "wie",
    "wer",
    "wen",
    "wem",
    "wo",
    "wann",
    "warum",
    "wieso",
    "welche",
    "welcher",
    "welches",
    "welchen",
    "noch",
    "dann",
    "denn",
    "da",
    "dort",
    "hier",
    "doch",
    "schon",
    "nur",
    "auch",
    "als",
    "wenn",
    "ob",
    "dass",
    "nicht",
    "kein",
    "keine",
    "keinen",
    "nein",
    "ja",
    "alle",
    "alles",
    "allen",
    "etwas",
    "nichts",
    "viel",
    "viele",
    "mehr",
    "sehr",
    "gerade",
    "jetzt",
    "wieder",
    "immer",
    "eben",
    "eigentlich",
];

fn fold(word: &str) -> String {
    let mut out = String::new();
    for c in word.chars().flat_map(char::to_lowercase) {
        match c {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            'é' | 'è' | 'ê' => out.push('e'),
            'á' | 'à' | 'â' => out.push('a'),
            _ => out.push(c),
        }
    }
    out
}

// The same cut on both sides of a comparison. Enough for plurals in both languages
// (files/file, issues/issue, Dateien/Datei), not a linguistic stem.
fn stem(mut word: String) -> String {
    for end in ['s', 'n', 'e'] {
        if word.len() > 3 && word.ends_with(end) {
            word.pop();
        }
    }
    word
}

/// Split at anything that is not a letter or digit and at camelCase humps.
fn words(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut word = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            continue;
        }
        let hump = c.is_uppercase()
            && i > 0
            && (chars[i - 1].is_lowercase()
                || (chars[i - 1].is_uppercase()
                    && chars.get(i + 1).is_some_and(|n| n.is_lowercase())));
        if hump && !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
        word.push(c);
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

pub fn tokens(text: &str) -> Vec<String> {
    words(text)
        .into_iter()
        .filter(|w| !STOP.contains(&w.to_lowercase().as_str()))
        .map(|w| stem(fold(&w)))
        .collect()
}

/// True if `name` appears in the request as its own word, for example `mcp__x__y`.
pub fn mentions(text: &str, name: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-')))
        .any(|w| w == name)
}

#[test]
fn identifiers_umlauts_and_plurals_meet() {
    assert_eq!(tokens("read_fileRange"), ["read", "fil", "rang"]);
    assert_eq!(tokens("HTTPServer-status"), ["http", "server", "statu"]);
    assert_eq!(tokens("Änderungen prüfen"), tokens("aenderung pruefe"));
    assert_eq!(tokens("Dateien"), tokens("Datei"));
    assert_eq!(tokens("the files"), tokens("file"));
    assert_eq!(tokens("öffne die Straße 12"), ["oeffn", "strass", "12"]);
    assert!(tokens("  —  ").is_empty());
    assert!(mentions("use `tickets__close` now", "tickets__close"));
    assert!(!mentions("use tickets__close_all", "tickets__close"));
}
