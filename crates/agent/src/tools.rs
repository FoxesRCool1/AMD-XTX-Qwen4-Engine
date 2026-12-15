use super::*;
use session::State;
use wire::Call;
use workspace::{Objects, fingerprint};

#[derive(Default, Clone)]
pub struct Policy {
    pub edit: bool,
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
    pub fn schemas(&self) -> Vec<Value> {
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
        (if self.remote { external } else { SCHEMAS }).iter().filter(|(n,_,_)|match *n{
            "apply_patch"=>self.edit,
            "run_check"=>self.check.is_some(),
            _=>true,
        }).map(|(name,desc,fields)|{
            let mut props=json!({});
            let mut required=Vec::new();
            for f in fields.split_whitespace(){
                if !f.starts_with('?'){required.push(f)}
                let key=f.trim_start_matches('?');
                props[key]=if matches!(key,"start"|"end"){json!({"type":"integer","minimum":1})}else{json!({"type":"string"})};
            }
            json!({"type":"function","function":{"name":name,"description":desc,"parameters":{"type":"object","properties":props,"required":required,"additionalProperties":false}}})
        }).collect()
    }
    pub fn validate(&self, c: &Call) -> Result<Value> {
        let a: Value = serde_json::from_str(&c.arguments)?;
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
                Some("integer") => ensure!(
                    v.as_u64().is_some_and(|n| (1..=10000000).contains(&n)),
                    "invalid line"
                ),
                Some("string") => ensure!(v.is_string(), "expected string"),
                _ => bail!("unexpected argument {k}"),
            }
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
        "read_range" => json!([a["path"], range(a)]),
        "document_read" => json!([a["id"], range(a)]),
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
    let p = a["path"].as_str().unwrap_or_default();
    let (start, end) = range(a);
    ensure!(end >= start, "inverted range");
    let mut result = json!({"snapshot":fingerprint(&s.tree)});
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
            contents
                .lines()
                .enumerate()
                .take(end)
                .skip(start - 1)
                .map(|(i, l)| format!("{}: {l}", i + 1))
                .collect::<Vec<_>>()
                .join("\n")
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
    result["truncated"] = json!(text.len() > 4096);
    result["preview"] = json!(&text[..text.floor_char_boundary(4096)]);
    Ok(result)
}
pub async fn execute(
    obj: &Objects,
    s: &mut State,
    policy: &Policy,
    c: &Call,
    a: &Value,
) -> Result<Value> {
    let field = |k: &str| a[k].as_str().unwrap_or_default();
    match c.name.as_str() {
        "apply_patch" => {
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
