//! The function schema is authoritative locally, even for lossy projections.
use super::*;
use std::collections::HashSet;

pub(crate) fn projection(tools: &[Value]) -> Result<()> {
    let mut names = HashSet::new();
    for tool in tools {
        let f = &tool["function"];
        let name = f["name"].as_str().context("missing tool name")?;
        ensure!(
            tool["type"] == "function" && !name.is_empty() && names.insert(name),
            "invalid or duplicate tool name"
        );
        contract(&f["parameters"])?;
    }
    Ok(())
}

fn parameters<'a>(schemas: &'a [Value], name: &str) -> Result<&'a Value> {
    let mut matches = schemas.iter().filter(|t| t["function"]["name"] == name);
    let schema = matches.next().context("unknown or forbidden tool")?;
    ensure!(matches.next().is_none(), "duplicate tool name");
    Ok(&schema["function"]["parameters"])
}

pub(crate) fn contract(p: &Value) -> Result<()> {
    ensure!(
        p["type"] == "object" && ::routing::schema::unsupported(p).is_empty(),
        "unsupported tool schema"
    );
    representable(p)
}

fn representable(p: &Value) -> Result<()> {
    if p.is_boolean() {
        return Ok(());
    }
    for (key, value) in p.as_object().context("invalid tool schema")? {
        let valid = match key.as_str() {
            "minimum" | "maximum" | "exclusiveMinimum" | "exclusiveMaximum" => value.is_number(),
            "minLength" | "maxLength" | "minItems" | "maxItems" => value.is_u64(),
            "type" => {
                value.is_string()
                    || value
                        .as_array()
                        .is_some_and(|a| !a.is_empty() && a.iter().all(Value::is_string))
            }
            "enum" => value.is_array(),
            _ => true,
        };
        ensure!(valid, "invalid schema keyword {key}");
    }
    if let Some(keys) = p.get("required") {
        for key in keys.as_array().context("invalid required keys")? {
            let name = key.as_str().context("invalid required key")?;
            ensure!(
                p["properties"].get(name).is_some_and(|s| s != false),
                "unrepresentable required parameter"
            );
        }
    }
    if let Some(props) = p.get("properties") {
        for prop in props.as_object().context("invalid properties")?.values() {
            representable(prop)?;
        }
    }
    for key in ["items", "additionalProperties"] {
        if let Some(child) = p.get(key) {
            representable(child)?;
        }
    }
    for key in ["oneOf", "anyOf", "allOf"] {
        if let Some(values) = p.get(key) {
            for child in values.as_array().context("invalid alternatives")? {
                representable(child)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn validate(p: &Value, a: &Value) -> Result<()> {
    contract(p)?;
    ::routing::schema::check(p, a)
}

pub(crate) fn mcp_input(p: &Value, a: &Value) -> Result<()> {
    contract(p)?;
    ::routing::schema::check_mcp(p, a)
}

impl Policy {
    pub fn validate(&self, state: &State, c: &Call) -> Result<Value> {
        let a: Value = wire::parse(c.arguments.as_bytes())?;
        // A routed call is checked against its schema at the gate, as feedback for the model.
        if self.route.declared(&c.name)? {
            ensure!(a.is_object(), "expected object");
            return Ok(a);
        }
        let schemas = self.schemas_for(state);
        let p = parameters(&schemas, &c.name)?;
        if self.external(&c.name) {
            mcp::safe_text(&a.to_string())?;
            mcp_input(p, &a)?;
            return Ok(a);
        }
        for k in p["required"].as_array().unwrap() {
            ensure!(a[k.as_str().unwrap()].is_string(), "missing {k}")
        }
        for (k, v) in a.as_object().context("arguments")? {
            match p["properties"][k]["type"].as_str() {
                Some("boolean") => ensure!(v.is_boolean(), "expected boolean"),
                Some("integer") => {
                    let prop = &p["properties"][k];
                    let min = prop["minimum"].as_u64().unwrap_or(1);
                    let max = if self.repository()
                        && c.name == "read_range"
                        && repository::artifact_id(&a).is_some()
                    {
                        u32::MAX as u64
                    } else {
                        prop["maximum"].as_u64().unwrap_or(10_000_000)
                    };
                    ensure!(
                        v.as_u64().is_some_and(|n| (min..=max).contains(&n)),
                        "invalid line"
                    );
                }
                Some("array") => edits::validate_replacements(v)?,
                Some("string") => ensure!(v.is_string(), "expected string"),
                // A search scope, see tools/scope.rs. It is no schema field.
                None if k == "path" && c.name == "search" && !self.remote => {
                    ensure!(v.is_string(), "expected string")
                }
                _ => bail!("unexpected argument {k}"),
            }
        }
        if self.handles() && c.name == "apply_patch" {
            let multi = a.get("replacements").is_some();
            ensure!(
                a.get("old").is_some() != multi && a.get("new").is_some() != multi,
                "invalid patch: use old and new or replacements"
            );
        }
        let mut declared = a.clone();
        if c.name == "search" && !self.remote {
            declared
                .as_object_mut()
                .context("arguments")?
                .remove("path");
        }
        ::routing::schema::check(p, &declared)?;
        Ok(a)
    }
}
