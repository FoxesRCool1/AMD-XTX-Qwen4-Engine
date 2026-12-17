//! `read_symbol`: one definition instead of a page of file. Rust is parsed, everything
//! else is a labelled text match. An ambiguous name returns the candidates, not a guess.
use super::*;
use proc_macro2::Span;
use syn::{ImplItem, Item, TraitItem, spanned::Spanned};
use workspace::{Objects, fingerprint};

const LIMIT: usize = 16 * 1024;
const CANDIDATES: usize = 20;

#[derive(Serialize, Clone, PartialEq, Debug)]
struct Found {
    path: String,
    kind: &'static str,
    name: String,
    start: usize,
    end: usize,
}

struct Scan<'a> {
    path: &'a str,
    name: &'a str,
    out: Vec<Found>,
}
impl Scan<'_> {
    // `outer` is the module, type or trait around an item, as in `State::status`.
    fn add(&mut self, kind: &'static str, outer: &str, ident: &str, span: Span) {
        let full = if outer.is_empty() {
            ident.to_owned()
        } else {
            format!("{outer}::{ident}")
        };
        if ident == self.name || full == self.name || full.ends_with(&format!("::{}", self.name)) {
            self.out.push(Found {
                path: self.path.into(),
                kind,
                name: full,
                start: span.start().line,
                end: span.end().line,
            });
        }
    }
    fn items(&mut self, items: &[Item], outer: &str) {
        for item in items {
            let span = item.span();
            let nested = |name: &str| {
                if outer.is_empty() {
                    name.to_owned()
                } else {
                    format!("{outer}::{name}")
                }
            };
            match item {
                Item::Fn(x) => self.add("fn", outer, &x.sig.ident.to_string(), span),
                Item::Struct(x) => self.add("struct", outer, &x.ident.to_string(), span),
                Item::Enum(x) => self.add("enum", outer, &x.ident.to_string(), span),
                Item::Union(x) => self.add("union", outer, &x.ident.to_string(), span),
                Item::Const(x) => self.add("const", outer, &x.ident.to_string(), span),
                Item::Static(x) => self.add("static", outer, &x.ident.to_string(), span),
                Item::Type(x) => self.add("type", outer, &x.ident.to_string(), span),
                Item::Macro(x) => {
                    if let Some(i) = &x.ident {
                        self.add("macro", outer, &i.to_string(), span);
                    }
                }
                Item::Mod(x) => {
                    let name = x.ident.to_string();
                    if let Some((_, items)) = &x.content {
                        self.add("mod", outer, &name, span);
                        self.items(items, &nested(&name));
                    }
                }
                Item::Trait(x) => {
                    let name = x.ident.to_string();
                    self.add("trait", outer, &name, span);
                    for t in &x.items {
                        if let TraitItem::Fn(f) = t {
                            let ident = f.sig.ident.to_string();
                            self.add("trait fn", &nested(&name), &ident, t.span());
                        }
                    }
                }
                Item::Impl(x) => {
                    let syn::Type::Path(ty) = &*x.self_ty else {
                        continue;
                    };
                    let Some(last) = ty.path.segments.last() else {
                        continue;
                    };
                    let name = nested(&last.ident.to_string());
                    for i in &x.items {
                        match i {
                            ImplItem::Fn(f) => {
                                self.add("method", &name, &f.sig.ident.to_string(), i.span())
                            }
                            ImplItem::Const(c) => {
                                self.add("const", &name, &c.ident.to_string(), i.span())
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

// Definition-like lines only, with a fixed excerpt. No claim about where the body ends.
fn by_text(path: &str, text: &str, name: &str) -> Vec<Found> {
    let pattern = format!(
        r"^\s*(?:export\s+|default\s+|async\s+|pub(?:\([^)]*\))?\s+|static\s+|unsafe\s+|const\s+)*(?:def|class|function|fn|func|struct|enum|trait|interface|type|const|let|var|macro_rules!)\s+{}\b",
        regex::escape(name)
    );
    let Ok(re) = regex::Regex::new(&pattern) else {
        return vec![];
    };
    let count = text.lines().count();
    text.lines()
        .enumerate()
        .filter(|(_, l)| re.is_match(l))
        .map(|(i, _)| Found {
            path: path.into(),
            kind: "text match",
            name: name.into(),
            start: i + 1,
            end: (i + 40).min(count),
        })
        .collect()
}

pub fn read(obj: &Objects, s: &State, a: &Value) -> Result<Value> {
    let name = a["name"].as_str().context("missing name")?.trim();
    let short = name.rsplit("::").next().unwrap_or(name);
    ensure!(
        !short.is_empty() && short.chars().all(|c| c.is_alphanumeric() || c == '_'),
        "give one name such as parse_date or State::status"
    );
    let only = a["path"].as_str();
    if let Some(path) = only {
        ensure!(s.tree.contains_key(path), "unknown path");
    }
    let (mut found, mut guessed, mut unparsed) = (vec![], vec![], vec![]);
    for (path, id) in &s.tree {
        if only.is_some_and(|p| p != path) {
            continue;
        }
        let text = obj.text(id)?;
        if !text.contains(short) {
            continue;
        }
        if path.ends_with(".rs") {
            match syn::parse_file(&text) {
                Ok(file) => {
                    let mut scan = Scan {
                        path,
                        name,
                        out: vec![],
                    };
                    scan.items(&file.items, "");
                    found.extend(scan.out);
                    continue;
                }
                Err(_) => unparsed.push(path.clone()),
            }
        }
        guessed.extend(by_text(path, &text, short));
    }
    let parsed = !found.is_empty();
    let list = if parsed { found } else { guessed };
    let mut out = json!({"snapshot":fingerprint(&s.tree),
        "analysis":if parsed {"parsed"} else {"text only, no parser for this language"}});
    if !unparsed.is_empty() {
        unparsed.truncate(5);
        out["not_parsed"] = json!(unparsed);
    }
    let [one] = list.as_slice() else {
        out["found"] = json!(list.len());
        out["candidates"] = json!(list[..list.len().min(CANDIDATES)]);
        out["note"] = json!(if list.is_empty() {
            "No definition found. Use search for other uses of the name."
        } else {
            "Several definitions. Call again with a path or a qualified name."
        });
        return Ok(out);
    };
    let id = &s.tree[&one.path];
    let text = obj.text(id)?;
    let mut source = String::new();
    for (i, line) in text.lines().enumerate().take(one.end).skip(one.start - 1) {
        if source.len() + line.len() + 8 > LIMIT {
            out["truncated"] = json!(true);
            out["next_start"] = json!(i + 1);
            break;
        }
        source.push_str(&format!("{}: {line}\n", i + 1));
    }
    for (key, value) in [
        ("path", json!(one.path)),
        ("kind", json!(one.kind)),
        ("name", json!(one.name)),
        ("version", json!(id)),
        ("start", json!(one.start)),
        ("end", json!(one.end)),
        ("source", json!(source)),
    ] {
        out[key] = value;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_is_parsed_and_the_rest_is_labelled() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("symbol-{}-{}", std::process::id(), stamp()));
        fs::create_dir(&dir)?;
        let obj = Objects(dir.clone());
        let mut s = State::default();
        let mut add = |path: &str, text: &str| {
            let id = obj.put(text).unwrap();
            s.tree.insert(path.into(), id);
        };
        add(
            "src/a.rs",
            "/// Adds.\npub fn add(a: i32) -> i32 {\n    a + 1\n}\nstruct S;\nimpl S {\n    fn run(&self) {\n        add(1);\n    }\n}\n",
        );
        add(
            "src/b.rs",
            "mod deep {\n    pub struct T;\n    impl T {\n        fn run() {}\n    }\n}\n",
        );
        add("src/broken.rs", "fn half( {\nfn other() {}\n");
        add("tool.py", "import os\n\ndef load(path):\n    return path\n");
        let get = |args: Value| read(&obj, &s, &args).unwrap();
        let one = get(json!({"name":"add"}));
        assert_eq!(
            (one["start"].as_u64(), one["end"].as_u64()),
            (Some(1), Some(4))
        );
        assert_eq!(one["analysis"], "parsed");
        assert!(one["source"].as_str().unwrap().contains("3:     a + 1"));
        let two = get(json!({"name":"run"}));
        assert_eq!(two["found"], 2);
        assert!(two.get("source").is_none());
        assert_eq!(get(json!({"name":"S::run"}))["path"], "src/a.rs");
        assert_eq!(
            get(json!({"name":"run","path":"src/b.rs"}))["name"],
            "deep::T::run"
        );
        let py = get(json!({"name":"load"}));
        assert!(py["analysis"].as_str().unwrap().starts_with("text only"));
        assert_eq!(
            (py["kind"].as_str(), py["start"].as_u64()),
            (Some("text match"), Some(3))
        );
        let broken = get(json!({"name":"other"}));
        assert_eq!(broken["not_parsed"], json!(["src/broken.rs"]));
        assert_eq!(broken["start"], 2);
        assert_eq!(get(json!({"name":"absent"}))["found"], 0);
        assert!(read(&obj, &s, &json!({"name":"a b"})).is_err());
        assert!(read(&obj, &s, &json!({"name":"add","path":"../x"})).is_err());
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
