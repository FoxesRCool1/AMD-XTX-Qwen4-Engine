//! A local, reviewed catalog file with canned results. For development and tests:
//! its tools read a table in memory, start no process and open no connection.
use crate::Entry;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Case {
    /// Every key must match the call. An empty object matches everything.
    #[serde(default)]
    pub args: Value,
    pub text: String,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Server {
    pub name: String,
    pub tools: Vec<Entry>,
    #[serde(default)]
    pub results: BTreeMap<String, Vec<Case>>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub version: u8,
    pub servers: Vec<Server>,
}

impl Catalog {
    pub fn read(path: &Path) -> Result<Self> {
        ensure!(
            path.metadata()
                .with_context(|| format!("{}", path.display()))?
                .len()
                <= 8 << 20,
            "catalog too large"
        );
        let mut c: Self =
            serde_json::from_slice(&std::fs::read(path)?).context("invalid catalog")?;
        ensure!(c.version == 1, "unsupported catalog version");
        for s in &mut c.servers {
            s.tools = std::mem::take(&mut s.tools)
                .into_iter()
                .map(|t| t.seal(&s.name, true))
                .collect::<Result<_>>()?;
            for name in s.results.keys() {
                ensure!(
                    s.tools.iter().any(|t| t.name == *name),
                    "result for unknown tool {name}"
                );
            }
        }
        Ok(c)
    }
}

impl Server {
    pub fn answer(&self, tool: &str, args: &Value) -> String {
        self.results
            .get(tool)
            .into_iter()
            .flatten()
            .find(|c| {
                c.args
                    .as_object()
                    .into_iter()
                    .flatten()
                    .all(|(k, v)| args.get(k) == Some(v))
            })
            .map_or_else(|| "No matching records.".into(), |c| c.text.clone())
    }
}
