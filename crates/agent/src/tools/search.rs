//! Ordered snapshot search. Only object reads and the literal prefilter
//! run concurrently. No worker publishes a partial page or changes state.
use super::*;
use regex::{Regex, RegexBuilder};
use repository::{PAGE, number};
use std::fmt::Write;

fn compile(pattern: &str, insensitive: bool) -> Result<Regex> {
    RegexBuilder::new(pattern)
        .case_insensitive(insensitive)
        .size_limit(1 << 20)
        .dfa_size_limit(1 << 20)
        .build()
        .context("invalid or oversized regex")
}

// Match the complete snapshot-relative path. Only ** crosses directories.
// Escape all other metacharacters, including dots in file extensions.
fn glob(pattern: &str) -> Result<Regex> {
    ensure!((1..=512).contains(&pattern.len()), "invalid glob");
    let mut re = String::from(r"\A");
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '?' => re.push_str("[^/]"),
            '*' if chars.next_if_eq(&'*').is_some() => {
                if chars.next_if_eq(&'/').is_some() {
                    re.push_str("(?:.*/)?");
                } else {
                    re.push_str(".*");
                }
            }
            '*' => re.push_str("[^/]*"),
            other => re.push_str(&regex::escape(&other.to_string())),
        }
    }
    re.push_str(r"\z");
    compile(&re, false)
}

struct Page {
    text: String,
    skip: usize,
    left: usize,
    next: usize,
    context: usize,
}

fn emit(out: &mut String, i: usize, line: &str, hit: Option<usize>) {
    let sep = if hit.is_some() { ':' } else { '-' };
    let from = line.floor_char_boundary(hit.unwrap_or(0).saturating_sub(128));
    let to = line.floor_char_boundary(line.len().min(from + 512));
    let prefix = if from == 0 { "" } else { "…" };
    let suffix = if to == line.len() { "" } else { "…" };
    write!(out, "\n{}{sep} {prefix}{}{suffix}", i + 1, &line[from..to]).unwrap();
}

impl Page {
    // False means at least one real hit remains. Only complete groups of
    // context + matching line count toward the next one-based cursor.
    fn file(&mut self, path: &str, text: &str, pattern: &Regex) -> bool {
        let lines: Vec<_> = text.lines().collect();
        let mut written = 0;
        for (i, line) in lines.iter().enumerate() {
            let Some(hit) = pattern.find(line) else {
                continue;
            };
            if self.skip > 0 {
                self.skip -= 1;
                continue;
            }
            if self.left == 0 {
                return false;
            }
            let old = self.text.len();
            if written == 0 {
                if old > 0 {
                    self.text.push('\n');
                }
                self.text.push_str(path);
            }
            for j in i.saturating_sub(self.context).max(written)..i {
                emit(&mut self.text, j, lines[j], None);
            }
            emit(&mut self.text, i, line, Some(hit.start()));
            written = i + 1;
            while written < lines.len() && written <= i + self.context {
                if pattern.is_match(lines[written]) {
                    break;
                }
                emit(&mut self.text, written, lines[written], None);
                written += 1;
            }
            if self.text.len() > PAGE {
                self.text.truncate(old);
                return false;
            }
            self.next += 1;
            self.left -= 1;
        }
        true
    }
}

type File<'a> = (&'a String, &'a String);

fn load(obj: &Objects, files: &[File], literal: Option<&str>) -> Vec<Result<Option<String>>> {
    files
        .iter()
        .map(|(_, id)| {
            let text = obj.text(id)?;
            Ok(literal.is_none_or(|q| text.contains(q)).then_some(text))
        })
        .collect()
}

pub(super) fn run(
    obj: &Objects,
    s: &State,
    a: &Value,
    start: usize,
    out: &mut Value,
) -> Result<String> {
    let query = a["query"].as_str().context("missing query")?;
    ensure!(!query.is_empty(), "empty query");
    ensure!(query.len() <= 4096, "query too long");
    let insensitive = a["ignore_case"] == true;
    let regex = a["regex"] == true;
    let pattern = if regex {
        compile(query, insensitive)?
    } else {
        compile(&regex::escape(query), insensitive)?
    };
    let literal = (!regex && !insensitive).then_some(query);
    let prefix = a["prefix"].as_str().unwrap_or_default();
    let filter = a["glob"].as_str().map(glob).transpose()?;
    let within = scope::of(a);
    scope::check(s, within)?;
    let files: Vec<_> = s
        .tree
        .iter()
        .filter(|(p, _)| p.starts_with(prefix) && filter.as_ref().is_none_or(|g| g.is_match(p)))
        .filter(|(p, _)| scope::holds(within, p))
        .collect();
    let mut page = Page {
        text: String::new(),
        skip: start - 1,
        left: number(a, "limit", 200),
        next: start,
        context: number(a, "context", 0),
    };
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    for batch in files.chunks(1024) {
        let chunk = batch.len().div_ceil(workers).max(64);
        let results = std::thread::scope(|scope| -> Result<Vec<_>> {
            let mut jobs = Vec::new();
            for part in batch[chunk.min(batch.len())..].chunks(chunk) {
                jobs.push(
                    std::thread::Builder::new()
                        .spawn_scoped(scope, move || load(obj, part, literal))?,
                );
            }
            let mut results = load(obj, &batch[..chunk.min(batch.len())], literal);
            for job in jobs {
                results.extend(
                    job.join()
                        .map_err(|_| anyhow::anyhow!("search worker stopped"))?,
                );
            }
            Ok(results)
        })?;
        for ((path, _), result) in batch.iter().zip(results) {
            if let Some(text) = result?
                && !page.file(path, &text, &pattern)
            {
                out["next_start"] = json!(page.next);
                return Ok(page.text);
            }
        }
    }
    Ok(page.text)
}
