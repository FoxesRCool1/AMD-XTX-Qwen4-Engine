//! Lightweight styling for visible code. Tokens never change the source text.
use super::*;
use regex::Regex;
use std::sync::LazyLock;
use viewport::Row;

const DIM: &str = "\x1b[38;2;156;156;173m";
const TEXT: &str = "\x1b[38;2;239;239;245m";
const FN: &str = "\x1b[38;2;142;204;255m";
const WORD: &str = "\x1b[38;2;199;167;255m";
const STR: &str = "\x1b[38;2;177;216;184m";
const NUM: &str = "\x1b[38;2;250;198;119m";

fn tokens(out: &mut String, text: &str, lang: &str) {
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"//.*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|\b[0-9]+(?:\.[0-9]+)?\b|[A-Za-z_$][A-Za-z_0-9$]*"#
    ).unwrap()
    });
    let lang = lang.to_ascii_lowercase();
    if !matches!(
        lang.as_str(),
        "js" | "javascript"
            | "ts"
            | "typescript"
            | "jsx"
            | "tsx"
            | "html"
            | "rust"
            | "rs"
            | "json"
            | "cpp"
            | "c"
            | "css"
            | "go"
            | "java"
    ) {
        out.push_str(text);
        return;
    }
    let mut pos = 0;
    for m in TOKENS.find_iter(text) {
        let s = m.as_str();
        let ink = match s.as_bytes()[0] {
            b'/' => DIM,
            b'"' | b'\'' => STR,
            b'0'..=b'9' => NUM,
            _ if matches!(
                s,
                "const"
                    | "let"
                    | "var"
                    | "function"
                    | "fn"
                    | "pub"
                    | "mut"
                    | "return"
                    | "for"
                    | "while"
                    | "loop"
                    | "if"
                    | "else"
                    | "break"
                    | "continue"
                    | "new"
                    | "async"
                    | "await"
                    | "true"
                    | "false"
                    | "null"
                    | "import"
                    | "from"
                    | "export"
                    | "class"
                    | "struct"
                    | "impl"
                    | "match"
                    | "use"
                    | "enum"
                    | "switch"
                    | "case"
                    | "type"
                    | "interface"
            ) =>
            {
                WORD
            }
            _ if text[m.end()..].starts_with('(')
                || lang == "html" && text[..m.start()].ends_with(['<', '/']) =>
            {
                FN
            }
            _ => continue,
        };
        out.push_str(&text[pos..m.start()]);
        out.push_str(ink);
        out.push_str(s);
        out.push_str(TEXT);
        pos = m.end();
    }
    out.push_str(&text[pos..]);
}

impl Ui {
    pub(super) fn code_row(&self, row: &Row, w: usize) -> String {
        let mut out = format!("  {}{DIM}", self.ink(style::Ink::Code));
        let room = w - 2;
        if let Some(n) = row.heading {
            let language = match row.text.as_str() {
                "js" | "javascript" => "JavaScript",
                "ts" | "typescript" => "TypeScript",
                "html" => "HTML",
                "rs" | "rust" => "Rust",
                "py" | "python" => "Python",
                name => name,
            };
            let name = render::clip(language, room - 4);
            let note = if n == 0 {
                String::new()
            } else if row.language.is_some() {
                format!("…  {n} lines above")
            } else {
                format!("{n} lines   ·   PgUp to expand")
            };
            let gap = room - 4 - name.width();
            let note = if note.width() < gap {
                note
            } else {
                String::new()
            };
            out += &format!("  {name}{}{note}  ", " ".repeat(gap - note.width()));
        } else if row.role == Role::Side {
            out += &render::clip(&format!("Side › {}", row.text), room);
            out += &" ".repeat(room.saturating_sub(7 + row.text.width()));
        } else {
            let num = row.number.map(|n| n.to_string()).unwrap_or_default();
            let prefix = format!(" {num:>5}  ");
            let budget = room - prefix.width();
            let text = render::clip(&row.text, budget);
            out += &prefix;
            out += TEXT;
            tokens(&mut out, &text, row.language.as_deref().unwrap_or(""));
            out += &" ".repeat(budget - text.width());
        }
        out
    }
}
