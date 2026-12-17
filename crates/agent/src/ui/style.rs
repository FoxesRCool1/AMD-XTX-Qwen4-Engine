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
            Normal => "\x1b[0;38;2;239;239;245;48;2;17;17;20m",
            Muted => "\x1b[0;38;2;170;170;185;48;2;17;17;20m",
            Accent => "\x1b[1;38;2;255;98;122;48;2;37;37;43m",
            Card => "\x1b[0;38;2;250;250;250;48;2;37;37;43m",
            Code => "\x1b[0;38;2;207;214;231;48;2;25;25;30m",
            Waiting => "\x1b[0;38;2;239;197;134;48;2;41;37;40m",
            Warm => "\x1b[0;38;2;239;197;134;48;2;17;17;20m",
            Good => "\x1b[0;38;2;167;211;175;48;2;17;17;20m",
            Bad => "\x1b[1;38;2;255;98;122;48;2;17;17;20m",
            Selected => "\x1b[1;38;2;143;200;247;48;2;17;17;20m",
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
                Role::Storage | Role::AutoSave | Role::Welcome | Role::Status | Role::Plain => {
                    Muted
                }
                Role::Tool | Role::Unverified => Warm,
                Role::Done => Good,
                Role::Connection | Role::Error => Bad,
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

impl Ui {
    fn user_card(&self, row: &Row, w: usize) -> String {
        let accent = self.ink(Ink::Accent);
        let card = self.ink(Ink::Card);
        let tag = if row.label.contains("YOU") || row.label.contains("UPDATE") {
            row.label.replacen("▌  ", "▌ › ", 1)
        } else {
            format!("{} ", row.label)
        };
        let mark = if let Some([h, m]) = row.stamp {
            format!("{h:02}:{m:02}  ")
        } else {
            String::new()
        };
        let space = w.saturating_sub(tag.width() + row.text.width());
        let mark = if space >= mark.len() + 2 {
            mark
        } else {
            String::new()
        };
        format!(
            "{accent}{tag}{card}{}{}\x1b[38;2;171;171;185m{mark}",
            row.text,
            " ".repeat(space - mark.len())
        )
    }

    pub(super) fn transcript_rows(&self, frame: &mut Vec<String>, w: usize, h: usize) {
        let reserve = if self.h >= 32
            && self.log.anchor.is_none()
            && self.log.active.is_some()
            && self.running
        {
            2
        } else {
            0
        };
        let divider = usize::from(self.h >= 32 && self.running && self.log.anchor.is_none());
        let rows = self.log.layout(w, h - reserve - divider, false, true);
        let pad = if self.h >= 32 && self.log.anchor.is_none() {
            format!(
                "{}▌{}{}",
                self.ink(Ink::Accent),
                self.ink(Ink::Card),
                " ".repeat(w - 1)
            )
        } else {
            String::new()
        };
        let mut spare = h - rows.len();
        let mut padding = false;
        for (i, row) in rows.iter().enumerate() {
            if self.log.anchor.is_none() && row.role == Role::Storage {
                if row.label == "· " {
                    let info = "Messages, project files and tool results are saved unencrypted.";
                    frame.push(format!(
                        "  {}{}",
                        self.ink(Ink::Muted),
                        render::clip(info, w - 2)
                    ));
                }
            } else if self.log.anchor.is_none()
                && row.role == Role::Connection
                && !self.config.is_null()
            {
                continue;
            } else if row.role == Role::Welcome {
                if self.log.active.is_none() && spare >= 3 {
                    let name = render::clip(&clean(&self.session).replace('\n', " "), w - 20);
                    let tag = "▌  ◆  SESSION   ";
                    let padded = spare >= 5 && !pad.is_empty();
                    if padded {
                        frame.push(pad.clone());
                        spare -= 2;
                    }
                    frame.push(format!(
                        "{}{tag}{}{name}{}",
                        self.ink(Ink::Accent),
                        self.ink(Ink::Card),
                        " ".repeat(w - tag.width() - name.width())
                    ));
                    if padded {
                        frame.push(pad.clone());
                    }
                    frame.push(String::new());
                    frame.push(format!(
                        "  {}Type a task below or use {}/help{} for commands.",
                        self.ink(Ink::Muted),
                        self.ink(Ink::Normal),
                        self.ink(Ink::Muted)
                    ));
                    frame.push(String::new());
                    spare -= 3;
                }
            } else if row.role.user() {
                if !pad.is_empty() && spare >= 2 && (i == 0 || !rows[i - 1].role.user()) {
                    padding = true;
                    spare -= 2;
                    frame.push(pad.clone());
                }
                frame.push(self.user_card(row, w));
                if padding && rows.get(i + 1).is_none_or(|r| !r.role.user()) {
                    frame.push(pad.clone());
                    padding = false;
                }
            } else if row.role == Role::Unverified && row.label == "~ " && row.text.width() <= w - 4
            {
                frame.push(format!(
                    "  {}◇ {}",
                    self.ink(Ink::Warm),
                    render::clip(&row.text, w - 4)
                ));
            } else if row.code {
                frame.push(self.code_row(row, w));
                if row.heading.is_some() && spare > 0 && self.h >= 32 {
                    frame.push(format!(
                        "  {}  \x1b[38;2;53;53;61m{}  ",
                        self.ink(Ink::Code),
                        "─".repeat(w - 6)
                    ));
                    spare -= 1;
                }
            } else {
                frame.push(self.paint(row, w));
            }
        }
    }
}
