use super::*;
use std::fmt::Write as _;

// Stable line IDs are independent of terminal width. Only wrap the viewport.
#[derive(Default)]
pub(super) struct Log {
    lines: VecDeque<(usize, String)>,
    id: usize,
    anchor: Option<(usize, usize)>,
    bytes: usize,
}
impl Log {
    pub fn add(&mut self, prefix: &str, text: &str) {
        self.id += 1;
        self.lines.push_back((self.id, prefix.into()));
        self.bytes += prefix.len();
        self.append(text);
    }
    pub fn append(&mut self, text: &str) {
        for (i, s) in clean(text).replace('\t', "    ").split('\n').enumerate() {
            if i > 0 {
                self.id += 1;
                self.lines.push_back((self.id, String::new()));
            }
            if let Some((_, line)) = self.lines.back_mut() {
                line.push_str(s);
                self.bytes += s.len();
            }
        }
        while self.lines.len() > 20000 || self.bytes > 8 << 20 {
            let Some((_, line)) = self.lines.pop_front() else {
                break;
            };
            self.bytes -= line.len();
        }
    }
    pub fn scroll(&mut self, n: isize, w: usize) {
        let Some((last, text)) = self.lines.back() else {
            return;
        };
        if n == isize::MAX {
            self.anchor = None;
            return;
        }
        let (id, mut byte) = self.anchor.unwrap_or((*last, text.len()));
        let mut i = self.lines.len().saturating_sub(1 + last.saturating_sub(id));
        if self.lines[i].0 != id {
            byte = 0
        }
        for _ in 0..n.unsigned_abs() {
            let line = &self.lines[i].1;
            if n < 0 {
                let rows = wrap(&line[..byte], w);
                if rows.len() > 1 {
                    byte -= rows.last().unwrap().len();
                } else if i > 0 {
                    i -= 1;
                    byte = self.lines[i].1.len();
                } else {
                    break;
                }
            } else {
                if byte == line.len() {
                    if i + 1 == self.lines.len() {
                        break;
                    }
                    i += 1;
                    byte = 0;
                }
                byte += wrap(&self.lines[i].1[byte..], w)[0].len();
            }
        }
        let id = self.lines[i].0;
        self.anchor = (id != *last || byte != text.len()).then_some((id, byte));
    }
    fn view(&self, w: usize, h: usize) -> Vec<String> {
        let mut rows = vec![];
        let last = self.anchor.map_or(self.id, |a| a.0);
        let skip = self
            .id
            .saturating_sub(last)
            .min(self.lines.len().saturating_sub(1));
        for (id, s) in self.lines.iter().rev().skip(skip) {
            let s = if let Some((_, byte)) = self.anchor.filter(|(key, _)| key == id) {
                &s[..byte]
            } else {
                s.as_str()
            };
            if rows.len() >= h {
                break;
            }
            rows.extend(wrap(s, w).into_iter().rev().take(h - rows.len()));
        }
        rows.reverse();
        rows
    }
}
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
fn display_text(s: &str, ascii: bool) -> String {
    clean(s)
        .chars()
        .map(|c| match c {
            '\t' => ' ',
            _ if ascii && !c.is_ascii() => '?',
            _ => c,
        })
        .collect()
}
fn clip(s: &str, w: usize) -> String {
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
            visible("slots", format!("{} slots", num(&c["seqs"]))),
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
            visible("hint", hint.into()),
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
        if w >= 120 && here.width() + model.width() + 3 <= w {
            vec![format!("{here}   {model}")]
        } else {
            vec![here, model]
        }
    }
    pub fn render(&self) -> String {
        let w = self.w.saturating_sub(1).max(1);
        let h = self.h.max(1);
        let mut out = String::with_capacity(w.min(240) * h.min(120));
        let mut row = |i: usize, s: &str, color: u8| {
            if i >= h {
                return;
            }
            let s = display_text(s, self.ascii).replace('\n', " ");
            let _ = write!(out, "\x1b[{};1H\x1b[2K", i + 1);
            if !self.mono && color != 0 {
                let color = if self.prefs.high_contrast {
                    color + 60
                } else {
                    color
                };
                let _ = write!(out, "\x1b[{color}m");
            }
            out += &clip(&s, w);
            if !self.mono && color != 0 {
                out += "\x1b[0m";
            }
        };
        let status = if h >= 6 { self.status(w) } else { vec![] };
        let cursor = if self.ascii { "|" } else { "▏" };
        // Measure the exact glyphs sent to the terminal. Keep the editor's
        // byte offsets in the original UTF-8 draft.
        let prefix = format!(
            "> {}{cursor}",
            display_text(&self.draft[..self.pos], self.ascii)
        );
        let draft = wrap(
            &format!(
                "{prefix}{}",
                display_text(&self.draft[self.pos..], self.ascii)
            ),
            w,
        );
        let n = draft.len().min((h / 3).max(1));
        let last = if self.pos == self.draft.len() {
            draft.len()
        } else {
            wrap(&prefix, w).len().min(draft.len()).max(n)
        };
        let body = h.saturating_sub(n + status.len() + 1);
        if h > 1 {
            let scrolled = if self.log.anchor.is_some() {
                "[End: latest] "
            } else {
                ""
            };
            row(
                0,
                &format!(
                    "{scrolled}{}  | {} / {}  | {} queued",
                    self.notice,
                    self.session,
                    self.branch,
                    self.queue.len()
                ),
                if self.running { 33 } else { 32 },
            );
        }
        if self.panel.is_empty() {
            let lines = self.log.view(w, body);
            for i in 0..body {
                let s = lines.get(i).map_or("", String::as_str);
                let color = match s.chars().next() {
                    Some('!') => 31,
                    Some('+') => 32,
                    Some('~' | '-') => 33,
                    Some('>' | '#') => 34,
                    _ => 0,
                };
                row(i + 1, s, color);
            }
        } else {
            let choices = self.matches();
            let start = self.selected.saturating_sub(body.saturating_sub(2));
            row(
                1,
                &format!(
                    "{}   {}    [Enter select · Esc back]",
                    self.panel, self.filter
                ),
                34,
            );
            for i in 0..body.saturating_sub(1) {
                let j = i + start;
                if let Some((label, action)) = choices.get(j) {
                    if self.panel.starts_with("Copy") {
                        row(i + 2, label, 0);
                        continue;
                    }
                    row(
                        i + 2,
                        &format!("{} {label}", if self.selected == j { ">" } else { " " }),
                        if self.selected == j {
                            34
                        } else if self.engine_tab.is_some() && action.is_empty() {
                            33
                        } else {
                            0
                        },
                    );
                } else {
                    row(i + 2, "", 0);
                }
            }
        }
        let end = h - status.len();
        for (i, line) in draft[last - n..last].iter().enumerate() {
            row(end - n + i, line, 34);
        }
        for (i, line) in status.iter().enumerate() {
            row(end + i, line, 0);
        }
        out
    }
}

#[test]
fn resize_preserves_read_position() {
    let mut log = Log::default();
    log.add("", "1234水ab5678");
    log.scroll(-1, 4);
    assert_eq!(log.view(4, 1), ["水ab"]);
    log.append("more");
    log.add("", "tail");
    assert_eq!(log.view(8, 1), ["1234水ab"]);
    log.scroll(isize::MAX, 8);
    assert_eq!(log.view(8, 1), ["tail"]);
}
