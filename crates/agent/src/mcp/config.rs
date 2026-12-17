use super::*;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Catalog {
    pub servers: BTreeMap<String, Spec>,
    pub errors: Vec<String>,
}

fn read(file: &Path) -> Result<serde_json::Map<String, Value>> {
    ensure!(
        file.canonicalize()? == file && file.is_file() && file.metadata()?.len() < 65536,
        "unsafe MCP config"
    );
    let mut doc: Value = serde_json::from_slice(&fs::read(file)?)
        .map_err(|_| anyhow::anyhow!("invalid MCP config"))?;
    doc.get_mut("mcpServers")
        .and_then(Value::as_object_mut)
        .map(std::mem::take)
        .context("expected an object containing an mcpServers object")
}

pub(super) fn specs(root: &Path, trust: bool) -> Result<Catalog> {
    let mut catalog = Catalog::default();
    let mut files = vec![home()?.join("mcp.json")];
    if trust {
        files.push(root.join(".mcp.json"));
    }
    let mut seen = BTreeSet::new();
    for file in files {
        if !file.exists() {
            continue;
        }
        let servers = match read(&file) {
            Ok(servers) => servers,
            Err(e) => {
                catalog.errors.push(format!("{} · {e}", file.display()));
                continue;
            }
        };
        for (name, value) in servers {
            let parse = || -> Result<Spec> {
                session::name(&name)?;
                ensure!(safe_text(&name).is_ok(), "sensitive server name");
                let spec: Spec = serde_json::from_value(value).map_err(|_| {
                    anyhow::anyhow!("invalid MCP spec, env and credentials unsupported")
                })?;
                spec.validate()?;
                Ok(spec)
            };
            // A project must never shadow a user registration.
            if !seen.insert(name.clone()) {
                catalog.servers.remove(&name);
                catalog
                    .errors
                    .push(format!("{} · server name collision", file.display()));
                continue;
            }
            match parse() {
                Ok(spec) => {
                    catalog.servers.insert(name, spec);
                }
                Err(e) => {
                    let label = if session::name(&name).is_ok() && safe_text(&name).is_ok() {
                        &name
                    } else {
                        "invalid name"
                    };
                    catalog
                        .errors
                        .push(format!("{} · {label} · {e}", file.display()));
                }
            }
        }
    }
    if catalog.servers.is_empty() && !catalog.errors.is_empty() {
        bail!("{}", catalog.errors.join("\n"));
    }
    Ok(catalog)
}
