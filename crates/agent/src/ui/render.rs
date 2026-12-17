use super::*;
use std::fmt::Write as _;

use style::Ink;
pub fn wrap(s: &str, w: usize) -> Vec<String> {
    let mut rows = vec![];
    let mut line = String::new();
    let mut col = 0;
    for g in s.graphemes(true) {
        let len = g.width();
        if g == "\n" || (col + len > w && !line.is_empty()) {
            rows.push(std::mem::take(&mut line));
            col = 0;
            if g == "\n" {
                continue;
            }
        }
        col += len;
        line.push_str(g);
    }
    rows.push(line);
    rows
}
pub(super) fn display_text(s: &str, ascii: bool) -> String {
    clean(s)
        .chars()
        .map(|c| match c {
            '\t' => ' ',
            _ if ascii && !c.is_ascii() => '?',
            _ => c,
        })
        .collect()
}
pub(super) fn clip(s: &str, w: usize) -> String {
    let mut n = 0;
    s.graphemes(true)
        .take_while(|g| {
            n += g.width();
            n <= w
        })
        .collect()
}
fn num(v: &Value) -> String {
    v.as_u64().map_or("-".into(), |x| x.to_string())
}
impl Ui {
    fn status(&self, w: usize) -> Vec<String> {
        let c = &self.config;
        let effort = self.values.as_ref().map_or("-", |v| &v.effort);
        let name = if c["estimated"] == true {
            "REPLAY"
        } else {
            c["model_id"].as_str().unwrap_or(if c["seq_ctx"].is_u64() {
                "connected"
            } else {
                "disconnected"
            })
        };
        let rate = self.metrics["decode"]
            .as_f64()
            .map_or("-".into(), |n| format!("{n:.1}"));
        let ctx = &self.context;
        let used = if !self.running && self.metrics["used"].is_u64() {
            num(&self.metrics["used"])
        } else {
            num(&ctx["input"])
        };
        let cap = self
            .values
            .as_ref()
            .and_then(|v| v.settings.window)
            .map_or_else(|| num(&ctx["window"]), |n| n.to_string());
        let cap = if cap == "-" { num(&c["seq_ctx"]) } else { cap };
        let mut path = self.path.clone();
        let room = (w / 2).max(10);
        if path.width() > room {
            path = format!("{}...{}", clip(&path, room / 3), tail(&path, room / 2));
        }
        let visible = |key: &str, s: String| {
            if self.prefs.show(key) {
                s
            } else {
                String::new()
            }
        };
        let here = [
            visible("path", path),
            visible("git", self.git.clone()),
            visible(
                "slots",
                if w >= 80 {
                    if c["seqs"] == 1 {
                        "1 slot".into()
                    } else {
                        format!("{} slots", num(&c["seqs"]))
                    }
                } else {
                    String::new()
                },
            ),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("  ");
        let hint = if w < 70 { "F5" } else { "F5 Engine" };
        let percent = if w >= 76
            && let (Ok(n), Ok(limit)) = (used.parse::<f64>(), cap.parse::<f64>())
            && limit > 0.
        {
            format!(" {:.0}%", 100. * n / limit)
        } else {
            String::new()
        };
        let model = [
            visible("model", name.into()),
            visible("effort", effort.into()),
            visible("context", format!("ctx {used}/{cap}{percent}")),
            visible("decode", format!("last {rate} tok/s")),
            visible(
                "hint",
                if w < 49 || self.h < 16 {
                    hint.into()
                } else {
                    String::new()
                },
            ),
            visible(
                "probe",
                c["availability"]["state"]
                    .as_str()
                    .map(|s| format!("probe {s}"))
                    .unwrap_or_default(),
            ),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("  ");
        if w >= 80 && here.width() + model.width() + 3 <= w {
            vec![format!("{here}   {model}")]
        } else {
            vec![here, model]
        }
    }
    pub(super) fn editor_rows(&self, w: usize, h: usize) -> Vec<String> {
        let cursor = if self.ascii {
            "|"
        } else if self.styled() {
            "▊"
        } else {
            "▏"
        };
        let prompt = if w > 2 { "> " } else { "" };
        let prefix = format!(
            "{prompt}{}{cursor}",
            display_text(&self.draft[..self.pos], self.ascii)
        );
        let mut draft = wrap(
            &format!(
                "{prefix}{}",
                display_text(&self.draft[self.pos..], self.ascii)
            ),
            w,
        );
        let n = draft.len().min((h / 3).max(1));
        let before = wrap(&prefix, w);
        let at = before.len().min(draft.len()) - 1;
        let last = (at + 1).max(n);
        if self.styled() {
            let byte = before.last().unwrap().len() - cursor.len();
            for (i, line) in draft.iter_mut().enumerate().take(last).skip(last - n) {
                *line = self.editor_line(line, w, i == 0, (i == at).then_some(byte));
            }
        }
        draft.drain(last - n..last).collect()
    }

    fn flat(&self, text: &str, ink: Ink, w: usize) -> String {
        let text = clip(&display_text(text, self.ascii).replace('\n', " "), w);
        let pad = if matches!(ink, Ink::Editor | Ink::Waiting) {
            w - text.width()
        } else {
            0
        };
        format!("{}{text}{}", self.ink(ink), " ".repeat(pad))
    }

    pub(super) fn panel_rows(&self, w: usize, h: usize) -> Vec<String> {
        if h == 0 {
            return vec![];
        }
        let mut rows = vec![self.flat(
            &format!(
                "{}   {}    [Enter select · Esc back]",
                self.panel, self.filter
            ),
            Ink::Selected,
            w,
        )];
        let start = self.selected.saturating_sub(h.saturating_sub(2));
        for (i, (label, action)) in self
            .matches()
            .into_iter()
            .enumerate()
            .skip(start)
            .take(h - 1)
        {
            let selected = self.selected == i;
            let ink = if selected {
                Ink::Selected
            } else if self.engine_tab.is_some() && action.is_empty() {
                Ink::Warm
            } else {
                Ink::Normal
            };
            rows.push(if self.panel.starts_with("Copy") {
                self.flat(label, Ink::Normal, w)
            } else {
                self.flat(
                    &format!("{} {label}", if selected { ">" } else { " " }),
                    ink,
                    w,
                )
            });
        }
        rows
    }

    pub fn render(&self) -> String {
        let w = self.w.saturating_sub(1).max(1);
        let h = self.h.max(1);
        if self.styled() {
            return self.conversation(w - 1, h);
        }
        let editor = self.editor_rows(w, h);
        let waiting = self.waiting();
        let show_wait = waiting.is_some() && h > editor.len();
        let space = h - editor.len() - usize::from(show_wait);
        let header = space >= 3;
        let status = if space >= 6 { self.status(w) } else { vec![] };
        let rule = space >= 8;
        let help = space >= 12 && w >= 49 && self.prefs.show("hint");
        let body =
            space - usize::from(header) - status.len() - usize::from(rule) - usize::from(help);
        let mut rows = Vec::with_capacity(h);
        if header {
            let scroll = if self.log.anchor.is_some() {
                "[End: latest] "
            } else {
                ""
            };
            let title = format!(
                "{scroll}{}  | {} / {}  | {} queued",
                self.notice,
                self.session,
                self.branch,
                self.wait_count()
            );
            let title = if self.autosave && w >= title.width() + 24 {
                format!("{title}  | Auto-save")
            } else {
                title
            };
            let title = if w >= 80 && self.prefs.show("hint") && title.width() + 11 <= w {
                format!("Crimson    {title}")
            } else {
                title
            };
            rows.push(self.flat(
                &title,
                if self.running { Ink::Warm } else { Ink::Normal },
                w,
            ));
        }
        let bottom = rows.len() + body;
        if self.panel.is_empty() {
            for row in self.log.view(w, body, self.ascii) {
                rows.push(self.paint(&row, w));
            }
        } else {
            rows.extend(self.panel_rows(w, body));
        }
        rows.resize(bottom, String::new());
        if show_wait && let Some(message) = waiting {
            rows.push(self.flat(&message, Ink::Waiting, w));
        }
        for s in status {
            rows.push(self.flat(&s, Ink::Muted, w));
        }
        if rule {
            rows.push(self.flat(&if self.ascii { "-" } else { "─" }.repeat(w), Ink::Muted, w));
        }
        for s in editor {
            rows.push(self.flat(&s, Ink::Editor, w));
        }
        if help {
            rows.push(self.flat(
                if w >= 79 {
                    "Enter send    Ctrl+J newline    Ctrl+P actions    F5 Engine    Ctrl+O tools"
                } else {
                    "Enter send   Ctrl+P actions   F5 Engine"
                },
                Ink::Muted,
                w,
            ));
        }
        let mut out = String::with_capacity(w.min(240) * h.min(120));
        for (i, row) in rows.iter().enumerate() {
            let reset = if self.mono { "" } else { "\x1b[0m" };
            let _ = write!(out, "\x1b[{};1H\x1b[2K{row}{reset}", i + 1);
        }
        out
    }
}
