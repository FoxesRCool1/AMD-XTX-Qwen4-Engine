use super::*;
use viewport::Row;

#[derive(Clone, Copy)]
pub(super) enum Ink {
    Normal,
    Muted,
    Accent,
    Card,
    Code,
    Warm,
    Waiting,
    Good,
    Bad,
    Selected,
    Editor,
}

impl Ui {
    pub fn ink(&self, ink: Ink) -> &'static str {
        use Ink::*;
        if self.mono {
            return "";
        }
        if self.prefs.high_contrast || !self.truecolor {
            return match ink {
                Normal => "\x1b[0m",
                Muted => "\x1b[0;37m",
                Accent => "\x1b[1;91;44m",
                Card => "\x1b[1;97;44m",
                Code => "\x1b[0;97;40m",
                Warm | Waiting => "\x1b[1;93m",
                Good => "\x1b[1;92m",
                Bad => "\x1b[1;91m",
                Selected => "\x1b[1;96m",
                Editor => "\x1b[1;97m",
            };
        }
        match ink {
            Normal => "\x1b[0m",
            Muted => "\x1b[0;38;2;170;170;185m",
            Accent => "\x1b[1;38;2;255;98;122;48;2;37;37;43m",
            Card => "\x1b[0;38;2;250;250;250;48;2;37;37;43m",
            Code => "\x1b[0;38;2;207;214;231;48;2;25;25;30m",
            Waiting => "\x1b[0;38;2;239;197;134;48;2;41;37;40m",
            Warm => "\x1b[0;38;2;239;197;134m",
            Good => "\x1b[0;38;2;167;211;175m",
            Bad => "\x1b[1;38;2;255;98;122m",
            Selected => "\x1b[1;38;2;143;200;247m",
            Editor => "\x1b[0;38;2;250;250;250;48;2;24;24;29m",
        }
    }

    pub fn paint(&self, row: &Row, w: usize) -> String {
        use Ink::*;
        let ink = if row.code {
            Code
        } else if row.role.user() {
            Card
        } else {
            match row.role {
                Role::Side => Selected,
                Role::Status | Role::Plain => Muted,
                Role::Tool | Role::Unverified => Warm,
                Role::Done => Good,
                Role::Error => Bad,
                _ => Normal,
            }
        };
        let label = render::clip(&render::display_text(&row.label, self.ascii), w);
        let text = render::clip(&row.text, w - label.width());
        let mut out = String::new();
        if row.role.user() {
            out += self.ink(Accent);
        } else {
            out += self.ink(ink);
        }
        out += &label;
        if row.role.user() {
            out += self.ink(Card);
        }
        if row.code || row.role.user() {
            out += &text;
            out += &" ".repeat(w - label.width() - text.width());
        } else if matches!(row.role, Role::Assistant | Role::Side) {
            self.markdown(&mut out, &text, ink);
        } else {
            out += &text
        }
        out
    }

    // Only decorate balanced spans on a visible line. No rewriting of stored messages.
    fn markdown(&self, out: &mut String, mut s: &str, ink: Ink) {
        if let Some(item) = s.strip_prefix("- ").or_else(|| s.strip_prefix("* ")) {
            out.push_str(if self.ascii { "- " } else { "• " });
            s = item;
        }
        if self.mono {
            out.push_str(s);
            return;
        }
        while let Some(i) = s.find(['*', '`']) {
            out.push_str(&s[..i]);
            s = &s[i..];
            let (mark, style) = if s.starts_with("**") {
                ("**", "\x1b[1m")
            } else if s.starts_with('`') {
                ("`", self.ink(Ink::Selected))
            } else {
                out.push('*');
                s = &s[1..];
                continue;
            };
            let Some((inner, rest)) = s[mark.len()..].split_once(mark) else {
                break;
            };
            if inner.is_empty()
                || inner.trim() != inner
                || rest.starts_with(mark.chars().next().unwrap())
                || inner.contains(mark.chars().next().unwrap())
            {
                break;
            }
            out.push_str(style);
            out.push_str(inner);
            out.push_str(self.ink(ink));
            s = rest;
        }
        out.push_str(s);
    }
}
