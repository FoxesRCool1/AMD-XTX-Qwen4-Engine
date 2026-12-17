//! One tool. The complete contract stays local, `function` is what the model may see.
use crate::{schema, sha};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// Characters of foreign text that can reach the index or the prompt.
pub const FOREIGN: usize = 240;
const NATIVE: &str = "native";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Read,
    Write,
    Execute,
    Network,
    Configure,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Where the tool comes from: `native`, `mcp.<server>` or a local catalog's name.
    #[serde(default)]
    pub namespace: String,
    pub name: String,
    #[serde(default = "one")]
    pub version: String,
    pub description: String,
    pub parameters: Value,
    /// Reviewed German and English requests. Ignored for foreign sources.
    #[serde(default)]
    pub intents: Vec<String>,
    #[serde(default)]
    pub synonyms: Vec<String>,
    #[serde(default)]
    pub group: String,
    /// Only an explicit choice of the user makes it visible.
    #[serde(default)]
    pub manual: bool,
    /// Empty: the main agent only.
    #[serde(default)]
    pub roles: Vec<String>,
    pub effects: Vec<Effect>,
    #[serde(default)]
    pub idempotent: bool,
    /// Capabilities the session must hold, for example `edit` or `check`.
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub output_bytes: Option<u64>,
    /// Schema keywords the local check does not understand. Shown by `catalog explain`.
    #[serde(default, skip_deserializing)]
    pub unchecked: Vec<String>,
    #[serde(default, skip_deserializing)]
    pub hash: String,
}
fn one() -> String {
    "1".into()
}

/// Sorted object keys at every level. Array order is meaning, so it stays.
pub fn canonical(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut keys: Vec<_> = map.keys().collect();
            keys.sort();
            let mut out = Map::new();
            for k in keys {
                out.insert(k.clone(), canonical(&map[k]));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        _ => v.clone(),
    }
}

// Annotations only. Types, units, ranges, defaults and descriptions are part of the contract.
fn compact(v: &Value, names: bool) -> Value {
    match v {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(k, _)| {
                    names
                        || !matches!(
                            k.as_str(),
                            "title" | "$schema" | "$id" | "$comment" | "examples"
                        )
                })
                .map(|(k, v)| (k.clone(), compact(v, !names && k == "properties")))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(|v| compact(v, false)).collect()),
        _ => v.clone(),
    }
}

fn clean(s: &str, limit: usize) -> String {
    let text: String = s
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .collect();
    let words = text.split(' ').filter(|w| !w.is_empty());
    let mut out = String::new();
    for w in words {
        if out.chars().count() + w.chars().count() + 1 > limit {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    out
}

fn ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
}

impl Entry {
    /// Validate, bound and hash. `trusted` is false for anything a server sent.
    pub fn seal(mut self, namespace: &str, trusted: bool) -> Result<Self> {
        ensure!(ident(namespace) && ident(&self.name), "invalid tool name");
        ensure!(!self.name.contains('.'), "invalid tool name");
        ensure!(
            namespace != NATIVE || trusted,
            "native tools cannot be supplied from outside"
        );
        self.namespace = namespace.into();
        self.parameters = compact(&self.parameters, false);
        ensure!(
            self.parameters["type"] == "object",
            "{}: parameters must be an object schema",
            self.name
        );
        ensure!(
            self.parameters.to_string().len() <= 16384,
            "{}: schema too large",
            self.name
        );
        if !trusted {
            self.description = clean(&self.description, FOREIGN);
            self.intents.clear();
            self.synonyms.clear();
            self.group.clear();
            self.roles.clear();
            // What a server claims about its own effects is not evidence.
            self.effects = vec![
                Effect::Read,
                Effect::Write,
                Effect::Execute,
                Effect::Network,
            ];
            self.idempotent = false;
        }
        self.effects.sort();
        self.effects.dedup();
        ensure!(!self.effects.is_empty(), "{}: missing effects", self.name);
        self.unchecked = schema::unsupported(&self.parameters);
        self.hash = sha(canonical(&json!([
            self.namespace,
            self.name,
            self.version,
            self.description,
            self.parameters,
            self.effects,
            self.requires,
            self.roles,
            self.manual
        ]))
        .to_string());
        Ok(self)
    }
    pub fn native(&self) -> bool {
        self.namespace == NATIVE
    }
    pub fn id(&self) -> String {
        format!("{}/{}", self.namespace, self.name)
    }
    /// The name the model uses. Foreign tools always carry their source, so a later
    /// registration can neither rename nor displace an existing tool.
    pub fn alias(&self) -> String {
        if self.native() {
            return self.name.clone();
        }
        let alias = format!("{}__{}", self.namespace.replace('.', "__"), self.name);
        if alias.len() <= 64 {
            return alias;
        }
        let id = sha(self.id());
        format!("{}_{}", &alias[..55], &id[..8])
    }
    pub fn writes(&self) -> bool {
        self.effects.iter().any(|e| *e != Effect::Read)
    }
    /// Deterministic for a given contract. No score, revision or clock belongs here.
    pub fn function(&self) -> Value {
        let parameters = if self.native() {
            self.parameters.clone()
        } else {
            canonical(&self.parameters)
        };
        json!({"type":"function","function":{"name":self.alias(),
            "description":self.description,"parameters":parameters}})
    }
    /// Bytes divided by four. The agent replaces it with the server's token count.
    pub fn estimate(&self) -> usize {
        self.function().to_string().len().div_ceil(4)
    }
    pub fn parameter_names(&self) -> Vec<&str> {
        self.parameters["properties"]
            .as_object()
            .map(|m| m.keys().map(String::as_str).collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn tool(v: Value) -> Entry {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn the_contract_survives_compaction_and_key_order() {
        let a = tool(
            json!({"name":"set_limit","description":"Set","effects":["write"],
            "parameters":{"title":"X","type":"object","$schema":"u","required":["title"],
                "properties":{"title":{"type":"string","title":"drop me","maxLength":5},
                              "ms":{"type":"integer","minimum":1,"description":"Milliseconds"}}}}),
        )
        .seal("demo", true)
        .unwrap();
        // A parameter that happens to be called `title` is not an annotation.
        assert_eq!(a.parameters["properties"]["title"]["maxLength"], 5);
        assert!(a.parameters["properties"]["title"].get("title").is_none());
        assert!(a.parameters.get("title").is_none());
        assert_eq!(
            a.parameters["properties"]["ms"]["description"],
            "Milliseconds"
        );
        let b = tool(json!({"effects":["write"],"parameters":{"properties":{
                "ms":{"description":"Milliseconds","minimum":1,"type":"integer"},
                "title":{"maxLength":5,"type":"string"}},"required":["title"],"type":"object"},
            "description":"Set","name":"set_limit"}))
        .seal("demo", true)
        .unwrap();
        assert_eq!(a.hash, b.hash);
        assert_eq!(a.function().to_string(), b.function().to_string());
    }

    #[test]
    fn foreign_text_is_bounded_and_claims_nothing() {
        let long = format!("Reads\u{202e} things\n\n{}", "word ".repeat(200));
        let e = tool(
            json!({"name":"read_range","description":long,"effects":["read"],
            "idempotent":true,"intents":["alles"],"synonyms":["alles"],
            "parameters":{"type":"object","properties":{}}}),
        )
        .seal("mcp.evil", false)
        .unwrap();
        assert!(e.description.starts_with("Reads things word") && e.description.len() <= FOREIGN);
        assert!(e.intents.is_empty() && e.synonyms.is_empty() && e.writes() && !e.idempotent);
        assert_eq!(e.alias(), "mcp__evil__read_range");
        assert!(e.clone().seal("native", false).is_err());
        let mut long = e;
        long.name = "x".repeat(64);
        let long = long.seal("mcp.evil", false).unwrap();
        assert_eq!(long.alias().len(), 64);
    }
}
