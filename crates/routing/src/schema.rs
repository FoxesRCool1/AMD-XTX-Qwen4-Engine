//! A bounded JSON Schema check. Keywords it does not know are listed, not ignored silently.
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;

const KNOWN: &[&str] = &[
    "type",
    "properties",
    "required",
    "additionalProperties",
    "items",
    "enum",
    "const",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "minLength",
    "maxLength",
    "minItems",
    "maxItems",
    "anyOf",
    "oneOf",
    "allOf",
    // Annotations without effect on validity.
    "description",
    "title",
    "default",
    "examples",
    "format",
    "deprecated",
    "readOnly",
    "writeOnly",
    "$schema",
    "$id",
    "$comment",
];
const DEPTH: usize = 16;

pub fn unsupported(schema: &Value) -> Vec<String> {
    fn walk(s: &Value, at: &str, depth: usize, out: &mut Vec<String>) {
        let Some(map) = s.as_object() else { return };
        if depth > DEPTH {
            return out.push(format!("{at}: nesting"));
        }
        for (k, v) in map {
            if !KNOWN.contains(&k.as_str()) {
                out.push(format!("{at}/{k}"));
            }
            match k.as_str() {
                "properties" => {
                    for (name, v) in v.as_object().into_iter().flatten() {
                        walk(v, &format!("{at}/{name}"), depth + 1, out);
                    }
                }
                "items" | "additionalProperties" => walk(v, &format!("{at}/{k}"), depth + 1, out),
                "anyOf" | "oneOf" | "allOf" => {
                    for v in v.as_array().into_iter().flatten() {
                        walk(v, &format!("{at}/{k}"), depth + 1, out);
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = vec![];
    walk(schema, "", 0, &mut out);
    out.sort();
    out.dedup();
    out
}

fn is(v: &Value, ty: &str) -> bool {
    match ty {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        "number" => v.is_number(),
        // 3.0 is an integer in JSON Schema. Nothing is converted here.
        "integer" => v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|x| x.fract() == 0.),
        _ => false,
    }
}

pub fn check(schema: &Value, v: &Value) -> Result<()> {
    walk(schema, v, "arguments", 0, false)
}

/// Direct MCP uses JSON Schema's open-object default. Routed tools keep
/// the stricter allow-list for model-generated keys.
pub fn check_mcp(schema: &Value, v: &Value) -> Result<()> {
    walk(schema, v, "arguments", 0, true)
}

fn walk(s: &Value, v: &Value, at: &str, depth: usize, open: bool) -> Result<()> {
    ensure!(depth <= DEPTH, "{at}: nested too deeply");
    if let Some(b) = s.as_bool() {
        ensure!(b, "{at}: not allowed");
        return Ok(());
    }
    match &s["type"] {
        Value::String(ty) => ensure!(is(v, ty), "{at}: expected {ty}"),
        Value::Array(types) => ensure!(
            types.iter().filter_map(Value::as_str).any(|ty| is(v, ty)),
            "{at}: expected one of {}",
            s["type"]
        ),
        _ => {}
    }
    if let Some(options) = s["enum"].as_array() {
        ensure!(options.contains(v), "{at}: expected one of {}", s["enum"]);
    }
    if let Some(value) = s.get("const") {
        ensure!(value == v, "{at}: expected {value}");
    }
    if let Some(x) = v.as_f64() {
        let bound = |key: &str| s[key].as_f64();
        ensure!(
            bound("minimum").is_none_or(|m| x >= m)
                && bound("maximum").is_none_or(|m| x <= m)
                && bound("exclusiveMinimum").is_none_or(|m| x > m)
                && bound("exclusiveMaximum").is_none_or(|m| x < m),
            "{at}: out of range"
        );
    }
    let within = |n: usize, min: &str, max: &str| {
        s[min].as_u64().is_none_or(|m| n as u64 >= m)
            && s[max].as_u64().is_none_or(|m| n as u64 <= m)
    };
    if let Some(text) = v.as_str() {
        ensure!(
            within(text.chars().count(), "minLength", "maxLength"),
            "{at}: length out of range"
        );
    }
    if let Some(items) = v.as_array() {
        ensure!(
            within(items.len(), "minItems", "maxItems"),
            "{at}: item count out of range"
        );
        if let Some(schema) = s.get("items") {
            for (i, item) in items.iter().enumerate() {
                walk(schema, item, &format!("{at}[{i}]"), depth + 1, open)?;
            }
        }
    }
    if let Some(map) = v.as_object() {
        for key in s["required"].as_array().into_iter().flatten() {
            let key = key.as_str().context("invalid schema")?;
            ensure!(map.contains_key(key), "{at}: missing {key}");
        }
        for (key, value) in map {
            if let Some(schema) = s["properties"].get(key) {
                walk(schema, value, &format!("{at}.{key}"), depth + 1, open)?;
                continue;
            }
            // JSON Schema would accept an undeclared key. A model that invents one has
            // misread the tool, so it needs an explicit permission in the schema.
            match &s["additionalProperties"] {
                Value::Bool(true) => {}
                Value::Object(_) => walk(
                    &s["additionalProperties"],
                    value,
                    &format!("{at}.{key}"),
                    depth + 1,
                    open,
                )?,
                _ if (open || s.get("properties").is_none())
                    && s.get("additionalProperties").is_none() => {}
                _ => bail!("{at}: unexpected {key}"),
            }
        }
    }
    for item in s["allOf"].as_array().into_iter().flatten() {
        walk(item, v, at, depth + 1, open)?;
    }
    for (key, exact) in [("anyOf", false), ("oneOf", true)] {
        if let Some(options) = s[key].as_array() {
            let n = options
                .iter()
                .filter(|o| walk(o, v, at, depth + 1, open).is_ok())
                .count();
            ensure!(
                n == 1 || (n > 1 && !exact),
                "{at}: matches {n} alternatives"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_are_checked_and_never_repaired() {
        let s = json!({"type":"object","required":["id","tags"],"properties":{
            "id":{"type":"integer","minimum":1,"maximum":9},
            "unit":{"enum":["ms","s"]},
            "name":{"type":"string","maxLength":3},
            "tags":{"type":"array","maxItems":2,"items":{"type":"string"}},
            "at":{"type":["string","null"]},
            "where":{"type":"object","properties":{"x":{"type":"number"}},"required":["x"]}}});
        let ok = json!({"id":3,"tags":["a"],"unit":"s","name":"äöü","at":null,"where":{"x":1.5}});
        check(&s, &ok).unwrap();
        for (change, message) in [
            (json!({"id":"3"}), "arguments.id: expected integer"),
            (json!({"id":0}), "out of range"),
            (json!({"id":2.5}), "expected integer"),
            (json!({"unit":"min"}), "expected one of"),
            (json!({"name":"long"}), "length"),
            (json!({"tags":["a","b","c"]}), "item count"),
            (json!({"tags":[1]}), "arguments.tags[0]"),
            (json!({"where":{}}), "missing x"),
            (json!({"limit":5}), "unexpected limit"),
        ] {
            let mut bad = ok.clone();
            for (k, v) in change.as_object().unwrap() {
                bad[k] = v.clone();
            }
            let e = check(&s, &bad).unwrap_err().to_string();
            assert!(e.contains(message), "{e}");
        }
        assert!(
            check(&s, &json!({"id":3}))
                .unwrap_err()
                .to_string()
                .contains("tags")
        );
        assert!(check(&s, &json!([])).is_err());
    }

    #[test]
    fn alternatives_open_objects_and_unknown_keywords() {
        let s = json!({"type":"object","additionalProperties":{"type":"integer"}});
        check(&s, &json!({"a":1})).unwrap();
        assert!(check(&s, &json!({"a":"1"})).is_err());
        check(&json!({"type":"object"}), &json!({"free":"form"})).unwrap();
        let s = json!({"oneOf":[{"type":"string"},{"const":"x"}]});
        check(&s, &json!("y")).unwrap();
        assert!(check(&s, &json!("x")).is_err());
        let s = json!({"type":"object","properties":{"pattern":{"type":"string","pattern":"^a"},
            "r":{"$ref":"#/x"}},"patternProperties":{}});
        assert_eq!(
            unsupported(&s),
            ["/pattern/pattern", "/patternProperties", "/r/$ref"]
        );
    }
}
