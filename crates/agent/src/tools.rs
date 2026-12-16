use super::*;
use session::State;
use wire::Call;
use workspace::{Objects, fingerprint};

pub mod edits;
mod repository;
mod search;

#[derive(Default, Clone)]
pub struct Policy {
    pub edit: bool,
    pub trust: bool,
    pub control_tools: bool,
    pub control: control::native::Proposals,
    pub skill: Option<String>,
    pub loaded: Vec<mcp::Loaded>,
    pub edit_handles: bool,
    pub repo_tools: bool,
    pub route: route::Shared,
    pub remote: bool,
    pub pair_group: Option<String>,
    pub role: Option<String>,
    pub check: Option<String>,
}
const SCHEMAS: &[(&str, &str, &str)] = &[
    (
        "list_files",
        "List project paths. Use start for next page.",
        "?start",
    ),
    (
        "read_range",
        "Read numbered lines and version. 1-based inclusive, at most 200 lines.",
        "path ?start ?end",
    ),
    (
        "search",
        "Find literal substring, returning file paths and line numbers.",
        "query",
    ),
    ("git_diff", "Show changes from initial snapshot.", ""),
    (
        "apply_patch",
        "Replace exactly one old string with new. Use version from read_range, or version 'new' and empty old to create.",
        "path version old new",
    ),
    (
        "run_check",
        "Run the approved project check on the current snapshot.",
        "",
    ),
    (
        "document_search",
        "Find literal substring in attached documents.",
        "query",
    ),
    (
        "document_read",
        "Read document lines by attachment id.",
        "id ?start ?end",
    ),
];
impl Policy {
    pub fn handles(&self) -> bool {
        self.edit_handles && self.edit && !self.remote
    }
    pub fn repository(&self) -> bool {
        self.repo_tools && !self.remote
    }
    pub fn schemas_for(&self, s: &State) -> Vec<Value> {
        let mut schemas = self.schemas();
        if self.repository() && !s.attachments.iter().any(|d| d["text"].is_string()) {
            schemas.retain(|t| {
                !matches!(
                    t["function"]["name"].as_str(),
                    Some("document_search" | "document_read")
                )
            });
        }
        schemas
    }
    /// What the last request of this turn showed, or would show without routing.
    pub fn shown(&self, s: &State) -> Vec<Value> {
        let routed = self.route.shown(self);
        routed.unwrap_or_else(|| self.schemas_for(s))
    }
    /// Explicitly enabled tools that only the main agent may see.
    fn extras(&self) -> Vec<Value> {
        let mut list = vec![];
        if self.role.is_none() && !self.remote {
            if self.control_tools {
                list.extend(control::native::schemas());
            }
            list.extend(self.loaded.iter().map(mcp::Loaded::function));
        }
        list
    }
    fn schemas(&self) -> Vec<Value> {
        let external = &[
            (
                "read",
                "Read file prefix. For later lines use a focused terminal range.",
                "path",
            ),
            ("patch", "Apply a unified git diff", "diff"),
            ("search", "Literal search", "pattern"),
            (
                "terminal",
                "Run bash in the isolated task environment. Use focused tests and concise output.",
                "command",
            ),
        ];
        let mut schemas = Vec::new();
        for &(name, desc, fields) in if self.remote { external } else { SCHEMAS } {
            let (desc, fields) = match name {
                "list_files" if self.repository() => (
                    "List paths by prefix. start=1 expands directory counts.",
                    "?prefix ?start",
                ),
                "read_range" if self.repository() => (
                    "File lines and version, or bytes for path artifact:<id>. 1-based inclusive, 16 KiB.",
                    "path ?start ?end",
                ),
                "search" if self.repository() => (
                    "Literal or regex per line. Path glob ** recurses. Page by hit.",
                    "query ?prefix ?glob ?regex ?ignore_case ?context ?start ?limit",
                ),
                _ => (desc, fields),
            };
            match name {
                "apply_patch" if !self.edit => continue,
                "run_check" if self.check.is_none() => continue,
                "apply_patch" if self.handles() => {
                    schemas.extend(edits::schemas());
                    continue;
                }
                _ => {}
            }
            let mut props = json!({});
            let mut required = Vec::new();
            for f in fields.split_whitespace() {
                if !f.starts_with('?') {
                    required.push(f)
                }
                let key = f.trim_start_matches('?');
                props[key] = if matches!(key, "regex" | "ignore_case") {
                    json!({"type":"boolean"})
                } else if key == "context" {
                    json!({"type":"integer","minimum":0,"maximum":10})
                } else if key == "limit" {
                    json!({"type":"integer","minimum":1,"maximum":200})
                } else if matches!(key, "start" | "end") {
                    json!({"type":"integer","minimum":1})
                } else {
                    json!({"type":"string"})
                };
            }
            schemas.push(json!({"type":"function","function":{"name":name,"description":desc,"parameters":{"type":"object","properties":props,"required":required,"additionalProperties":false}}}));
        }
        schemas.extend(self.extras());
        schemas
    }
    fn external(&self, name: &str) -> bool {
        !self.remote && self.role.is_none() && self.loaded.iter().any(|t| t.qualified() == name)
    }
    pub fn validate(&self, c: &Call) -> Result<Value> {
        let a: Value = serde_json::from_str(&c.arguments)?;
        // A routed call is checked against its schema at the gate, as feedback for the model.
        if self.route.declared(&c.name)? {
            ensure!(a.is_object(), "expected object");
            return Ok(a);
        }
        if self.external(&c.name) {
            mcp::safe_text(&a.to_string())?;
            ensure!(a.is_object(), "expected object");
            return Ok(a);
        }
        let schema = self
            .schemas()
            .into_iter()
            .find(|t| t["function"]["name"] == c.name)
            .context("unknown or forbidden tool")?;
        let p = &schema["function"]["parameters"];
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
        Ok(a)
    }
}
fn range(a: &Value) -> (usize, usize) {
    let start = a["start"].as_u64().unwrap_or(1) as usize;
    let end = (a["end"].as_u64().unwrap_or((start + 99) as u64) as usize).min(start + 199);
    (start, end)
}

// Only immutable local observations belong in the persistent cache. Normalize
// defaults and the actual range so equivalent JSON requests share an entry.
pub fn read_key(s: &State, name: &str, a: &Value) -> Option<String> {
    let args = match name {
        "read_range" if s.repo_tools && repository::artifact_id(a).is_some() => return None,
        "read_range" if s.repo_tools && s.edit_handles => json!(["repo-handles-v2", a]),
        "read_range" | "list_files" | "search" if s.repo_tools => json!(["repo-v1", a]),
        // Old memos only marked byte truncation, even for partial ranges.
        "read_range" => json!(["range-v2", a["path"], range(a)]),
        "document_read" => json!(["range-v2", a["id"], range(a)]),
        "list_files" => json!(range(a).0),
        "git_diff" => json!(fingerprint(&s.base)),
        "search" | "document_search" => a.clone(),
        _ => return None,
    };
    Some(hash(
        json!([name, args, fingerprint(&s.tree), s.attachments]).to_string(),
    ))
}

pub fn read(obj: &Objects, s: &State, name: &str, a: &Value) -> Result<Value> {
    if s.repo_tools && matches!(name, "read_range" | "search" | "list_files") {
        return repository::read(obj, s, name, a);
    }
    let p = a["path"].as_str().unwrap_or_default();
    let (start, end) = range(a);
    ensure!(end >= start, "inverted range");
    let mut result = json!({"snapshot":fingerprint(&s.tree)});
    let mut partial = false;
    let text = match name {
        "list_files" => s
            .tree
            .keys()
            .skip(start - 1)
            .take(200)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n"),
        "git_diff" => obj.diff(&s.base, &s.tree)?,
        "read_range" | "document_read" => {
            let id = if name == "read_range" {
                s.tree.get(p).context("unknown path")?.as_str()
            } else {
                s.attachments
                    .iter()
                    .find(|d| d["id"] == a["id"])
                    .and_then(|d| d["text"].as_str())
                    .context("no document text")?
            };
            result["path"] = json!(p);
            result["version"] = json!(id);
            result["start"] = json!(start);
            let contents = obj.text(id)?;
            if name == "read_range" && contents.is_empty() {
                result["note"] = json!(
                    "Existing empty file. To fill it, use this version and an empty old string."
                );
            }
            let mut lines = contents.lines().enumerate();
            let text = lines
                .by_ref()
                .take(end)
                .skip(start - 1)
                .map(|(i, l)| format!("{}: {l}", i + 1))
                .collect::<Vec<_>>()
                .join("\n");
            partial = start != 1 || lines.next().is_some();
            text
        }
        "search" | "document_search" => {
            let q = a["query"].as_str().unwrap();
            ensure!(!q.is_empty(), "empty query");
            let mut hits = String::new();
            let files: Vec<_> = if name == "search" {
                s.tree
                    .iter()
                    .map(|(p, h)| (p.as_str(), h.as_str()))
                    .collect()
            } else {
                s.attachments
                    .iter()
                    .filter_map(|d| Some((d["id"].as_str()?, d["text"].as_str()?)))
                    .collect()
            };
            'files: for (p, id) in files {
                for (i, l) in obj.text(id)?.lines().enumerate() {
                    if l.contains(q) {
                        hits.push_str(&format!(
                            "{p}:{}: {}\n",
                            i + 1,
                            &l[..l.floor_char_boundary(512)]
                        ));
                        if hits.len() > 1 << 20 {
                            hits.push_str("[search limit]");
                            break 'files;
                        }
                    }
                }
            }
            hits
        }
        _ => bail!("unknown tool"),
    };
    result["artifact"] = json!(obj.put(&text)?);
    result["truncated"] = json!(partial || text.len() > 4096);
    result["preview"] = json!(&text[..text.floor_char_boundary(4096)]);
    Ok(result)
}
pub async fn execute(
    obj: &Objects,
    s: &mut State,
    policy: &Policy,
    reads: &edits::Reads,
    c: &Call,
    a: &Value,
    staging: &mut check::Staging,
) -> Result<Value> {
    if policy.external(&c.name)
        && let Some(t) = policy.loaded.iter().find(|t| t.qualified() == c.name)
    {
        return t.invoke(obj, a).await;
    }
    let field = |k: &str| a[k].as_str().unwrap_or_default();
    match c.name.as_str() {
        "apply_patch" | "write_file" => {
            ensure!(policy.edit, "read only");
            let path = field("path");
            match policy.role.as_deref() {
                Some("A") => ensure!(
                    !swarm::test_path(path),
                    "Tests belong to B. Stop after your production fix."
                ),
                Some("B") => ensure!(
                    swarm::test_path(path) && !s.base.contains_key(path),
                    "Only new regression test paths permitted."
                ),
                _ => {}
            }
            if policy.handles() {
                return edits::execute(obj, s, reads, &c.name, a);
            }
            ensure!(c.name == "apply_patch", "write_file disabled");
            let version = obj.edit(
                &mut s.tree,
                field("path"),
                field("version"),
                field("old"),
                field("new"),
            )?;
            Ok(json!({"version":version,"snapshot":fingerprint(&s.tree)}))
        }
        "run_check" => {
            s.counters.checks += 1;
            check::run(
                obj,
                &s.tree,
                &s.omitted,
                policy.check.as_deref().context("check denied")?,
                staging,
            )
            .await
        }
        name => {
            if name.contains("search") {
                s.counters.searches += 1;
            }
            read(obj, s, name, a)
        }
    }
}

#[cfg(test)]
mod benchmark;
