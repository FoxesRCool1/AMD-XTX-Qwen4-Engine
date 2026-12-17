//! Metadata for the agent's own tools, and the few that only exist with routing on.
use super::*;

pub const SEARCH: &str = "tool_search";
pub const INVOKE: &str = "invoke_tool";
const STATUS: &str = "task_status";
const ASK: &str = "request_user_input";

// name, effects, required capability, synonyms, requests in German and English
type Row = (
    &'static str,
    &'static [&'static str],
    &'static str,
    &'static str,
    [&'static str; 2],
);
const KNOWN: &[Row] = &[
    (
        "list_files",
        &["read"],
        "",
        "files paths directory Dateien Verzeichnis",
        ["Welche Dateien gibt es?", "Show the project files"],
    ),
    (
        "read_range",
        &["read"],
        "",
        "open show lines lesen anzeigen Zeilen",
        ["Zeig mir die Datei", "Read the file"],
    ),
    (
        "search",
        &["read"],
        "",
        "grep find text suchen finden",
        [
            "Suche im Code nach diesem Text",
            "Find this text in the code",
        ],
    ),
    (
        "git_diff",
        &["read"],
        "",
        "changes diff Änderungen",
        ["Was wurde geändert?", "What changed?"],
    ),
    (
        "apply_patch",
        &["write"],
        "edit",
        "edit change fix ändern korrigieren",
        ["Ändere diese Stelle", "Edit this code"],
    ),
    (
        "write_file",
        &["write"],
        "edit",
        "create new file anlegen schreiben",
        ["Lege eine Datei an", "Create a file"],
    ),
    (
        "run_check",
        &["execute"],
        "check",
        "tests verify testen prüfen",
        ["Führe die Tests aus", "Run the tests"],
    ),
    (
        "document_search",
        &["read"],
        "attachments",
        "attachment document Anhang Dokument",
        ["Suche im Anhang", "Search the attachment"],
    ),
    (
        "document_read",
        &["read"],
        "attachments",
        "attachment document Anhang Dokument",
        ["Lies den Anhang", "Read the attachment"],
    ),
];

fn object(props: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":props,"required":required,"additionalProperties":false})
}

// Only here with routing on, so the ordinary request never changes.
fn added(policy: &Policy, sources: &str) -> Vec<(Row, String, Value)> {
    let none = object(json!({}), &[]);
    let find = if sources.is_empty() {
        "Find a further tool by what it should do.".to_owned()
    } else {
        format!("Find a further tool by what it should do. Sources: {sources}.")
    };
    let mut list = vec![
        ((SEARCH, &["read"] as &[_], "", "", ["", ""]), find,
            object(json!({"query":{"type":"string","minLength":2,"maxLength":400},
                "limit":{"type":"integer","minimum":1,"maximum":8}}), &["query"])),
        ((INVOKE, &["read"], "", "", ["", ""]),
            "Call a tool that tool_search returned, with its handle and arguments that match its parameters.".into(),
            object(json!({"handle":{"type":"string"},"arguments":{"type":"object"}}), &["handle","arguments"])),
        ((STATUS, &["read"], "", "progress Stand", ["Wie ist der Stand?", "What is the state of the task?"]),
            "State of this task: changed files, last check, open action.".into(), none.clone()),
        ((ASK, &["read"], "", "question Rückfrage", ["Frag den Nutzer", "Ask the user"]),
            "Ask the user one question that blocks the task. Ends this turn.".into(),
            object(json!({"question":{"type":"string","minLength":3,"maxLength":1000}}), &["question"])),
        (("read_symbol", &["read"], "", "function method struct definition body Funktion Methode Definition Quelltext",
            ["Zeig mir die Funktion parse_date", "Show the definition of this struct"]),
            "Source of one named function, method or type, with file, lines and version. Parses Rust, other languages by text.".into(),
            object(json!({"name":{"type":"string","minLength":1,"maxLength":200},"path":{"type":"string"}}), &["name"])),
        (("get_test_evidence", &["read"], "", "test result proof Testergebnis Nachweis",
            ["Welcher Stand wurde getestet?", "What exactly did the last test run cover?"]),
            "What the last check covered: scope, exit status, time, snapshot, and whether it still applies.".into(), none.clone()),
    ];
    if !policy.control_tools {
        let modes = control::LEVELS;
        list.extend([
            (("engine_status", &["read"] as &[_], "", "settings limits Einstellungen", ["Welche Einstellungen sind aktiv?", "Which settings are active?"]),
                "Session settings and the limits of the running engine.".into(), none.clone()),
            (("engine_models", &["read"], "", "model Modell", ["Welches Modell läuft?", "Which model is loaded?"]),
                "The model this engine serves.".into(), none.clone()),
            (("engine_configure", &["configure"], "", "effort context window Einstellungen ändern Kontext", ["Setze 64k und Effort low", "Set the context to 64k"]),
                "Propose session settings together. All are checked as one change, and the user confirms it.".into(),
                json!({"type":"object","additionalProperties":false,"properties":{
                    "effort":{"enum":modes},"context_ki":{"enum":crate::budget::WINDOWS_KI},
                    "output_tokens":{"type":"integer","minimum":1,"maximum":crate::budget::MAX_OUTPUT},
                    "thinking_tokens":{"type":"integer","minimum":0,"maximum":262143},
                    "temperature":{"type":"number","minimum":0,"maximum":2}}})),
            (("engine_restore", &["configure"], "", "undo previous settings zurücksetzen", ["Stell die alten Einstellungen wieder her", "Restore the previous settings"]),
                "Propose the settings from before the last change. The user confirms it.".into(), none),
        ]);
    }
    list
}

fn entry(row: &Row, description: &str, parameters: &Value) -> Result<Entry> {
    let (name, effects, needs, synonyms, intents) = row;
    let words: Vec<_> = synonyms.split_whitespace().collect();
    let intents: Vec<_> = intents.iter().filter(|s| !s.is_empty()).collect();
    let requires: Vec<_> = Some(needs).filter(|s| !s.is_empty()).into_iter().collect();
    serde_json::from_value::<Entry>(json!({"name":name,"description":description,
        "parameters":parameters,"effects":effects,"requires":requires,"synonyms":words,
        "intents":intents,"group":"core","idempotent":*effects == ["read"]}))?
    .seal("native", true)
}

/// `base` is today's tool list, with its exact wording and schema.
pub fn entries(base: &[Value], policy: &Policy, sources: &str) -> Result<Vec<Entry>> {
    let mut list = vec![];
    for tool in base {
        let f = &tool["function"];
        let name = f["name"].as_str().context("unnamed tool")?;
        let text = f["description"].as_str().unwrap_or_default();
        let row = KNOWN.iter().find(|r| r.0 == name);
        // engine_plan and engine_apply from --control-tools are proposals for the host.
        let other: Row = ("", &["configure"], "", "", ["", ""]);
        let mut e = entry(row.unwrap_or(&other), text, &f["parameters"]);
        if row.is_none() {
            e = serde_json::from_value::<Entry>(json!({"name":name,"description":text,
                "parameters":f["parameters"],"effects":["configure"]}))?
            .seal("native", true);
        }
        list.push(e?);
    }
    for (row, text, parameters) in added(policy, sources) {
        list.push(entry(&row, &text, &parameters)?);
    }
    Ok(list)
}

/// Always shown next to the fixed tools. The rest has to be ranked or searched.
pub fn extra(core_only: bool, handles: bool) -> &'static [&'static str] {
    match (core_only, handles) {
        (true, _) => &[STATUS, ASK],
        (false, false) => &[STATUS, ASK, SEARCH],
        (false, true) => &[STATUS, ASK, SEARCH, INVOKE],
    }
}
pub fn core(snap: &Snapshot, fixed: &[String]) -> BTreeSet<String> {
    let mut ids: BTreeSet<_> = [SEARCH, INVOKE, STATUS, ASK]
        .map(|n| format!("native/{n}"))
        .into();
    ids.extend(fixed.iter().map(|n| format!("native/{n}")));
    ids.retain(|id| snap.get(id).is_some());
    ids
}
