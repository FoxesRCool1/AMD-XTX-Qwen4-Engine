//! Layout in cells. A reading position is a source line and byte offset,
//! independent of the current width, glyph set and follow-mode header.
use super::*;
use render::display_text;
use transcript::{Line, Preview};

pub(super) struct Row {
    pub role: Role,
    pub text: String,
    pub label: String,
    pub code: bool,
    block: usize,
    first: bool,
    pub language: Option<String>,
    pub number: Option<usize>,
    pub heading: Option<usize>,
    pub stamp: Option<[u8; 2]>,
}

impl Row {
    pub fn plain(role: Role, text: String) -> Self {
        Self {
            role,
            text,
            label: String::new(),
            code: false,
            block: 0,
            first: false,
            language: None,
            number: None,
            heading: None,
            stamp: None,
        }
    }
}

fn label(role: Role, w: usize, ascii: bool) -> &'static str {
    match role {
        Role::User if w < 50 => "YOU ",
        Role::User if ascii => "|  YOU  ",
        Role::User => "▌  YOU  ",
        Role::Question if ascii => "|  YOU / SIDE  ",
        Role::Question => "▌  YOU / SIDE  ",
        Role::Correction if ascii => "|  UPDATE  ",
        Role::Correction => "▌  UPDATE  ",
        Role::Side if ascii => "Side > ",
        Role::Side => "Side › ",
        Role::Tool => "~ ",
        Role::Status | Role::Storage | Role::AutoSave => "· ",
        Role::Done => "+ ",
        Role::Unverified => "~ ",
        Role::Error | Role::Connection => "! ",
        Role::Welcome | Role::Plain | Role::Assistant => "  ",
    }
}
fn width(role: Role, code: bool, w: usize, ascii: bool) -> usize {
    let gutter = if code && w >= 68 && matches!(role, Role::Assistant | Role::Side) {
        9
    } else {
        0
    };
    let n = w
        .saturating_sub(
            label(role, w, ascii).width() + gutter + usize::from(role.user() && w >= 68),
        )
        .max(1);
    if role == Role::Assistant && !code {
        n.min(108)
    } else {
        n
    }
}

// Boundaries stay in original UTF-8 bytes even when --ascii expands a cluster.
fn breaks(s: &str, w: usize, ascii: bool, words: bool) -> Vec<usize> {
    let mut starts = vec![0];
    let mut col = 0;
    let mut space = (0, 0);
    for (i, g) in s.grapheme_indices(true) {
        let n = if ascii { g.chars().count() } else { g.width() };
        if col > 0 && col + n > w {
            if words
                && space.0 > *starts.last().unwrap()
                && space.1 >= w / 2
                && col - space.1 + n <= w
            {
                starts.push(space.0);
                col -= space.1;
            } else {
                starts.push(i);
                col = 0
            }
            space = (0, 0);
        }
        col += n;
        if g == " " {
            space = (i + 1, col);
        }
    }
    starts
}

fn rows(line: &Line, end: usize, w: usize, ascii: bool, limit: usize) -> Vec<Row> {
    let code = line.language.is_some();
    let role = line.role;
    let n = width(role, code, w, ascii);
    let s = &line.text[..end];
    let mut starts = breaks(s, n, ascii, role == Role::Assistant && !code);
    starts.push(s.len());
    starts
        .windows(2)
        .rev()
        .take(limit)
        .map(|p| {
            let first = line.id == line.block && p[0] == 0;
            let prefix = label(role, w, ascii);
            let label = if first || role == Role::Side {
                prefix.to_string()
            } else if role.user() && w >= 50 {
                format!(
                    "{}{}",
                    if ascii { "|" } else { "▌" },
                    " ".repeat(prefix.width() - 1)
                )
            } else {
                " ".repeat(prefix.width())
            };
            let text = if line.fence {
                if p[0] == 0 {
                    line.language.clone().unwrap_or_default()
                } else {
                    String::new()
                }
            } else {
                display_text(&s[p[0]..p[1]], ascii)
            };
            Row {
                role,
                label,
                code,
                block: line.block,
                number: (code && !line.fence && p[0] == 0).then_some(line.number),
                heading: (line.fence && !text.is_empty()).then_some(0),
                stamp: if first { line.stamp } else { None },
                text,
                first,
                language: line
                    .language
                    .clone()
                    .filter(|s| !s.is_empty() && !line.fence),
            }
        })
        .collect()
}

fn pin(p: &Preview, role: Role, w: usize, limit: usize, ascii: bool) -> Vec<Row> {
    let n = width(role, false, w, ascii);
    let mut out = vec![];
    for (i, s) in p.text.split('\n').enumerate() {
        let line = Line {
            id: p.block + i,
            block: p.block,
            role,
            text: s.into(),
            language: None,
            fence: false,
            stamp: p.stamp,
            number: 0,
        };
        out.extend(rows(&line, s.len(), w, ascii, usize::MAX).into_iter().rev());
        if out.len() > limit {
            break;
        }
    }
    if out.len() > limit {
        out.truncate(limit);
        if let Some(last) = out.last_mut() {
            let mark = if ascii { "..." } else { "…" };
            last.text = render::clip(&last.text, n.saturating_sub(mark.width())) + mark;
        }
    }
    out
}

impl Log {
    fn position(&self) -> Option<(usize, usize)> {
        let last = self.lines.back()?;
        let (id, byte) = self.anchor.unwrap_or((last.id, last.text.len()));
        let i = self
            .lines
            .len()
            .saturating_sub(1 + last.id.saturating_sub(id));
        Some((
            i,
            if self.lines[i].id == id {
                byte.min(self.lines[i].text.len())
            } else {
                0
            },
        ))
    }

    pub fn scroll(&mut self, n: isize, w: usize, ascii: bool) {
        if n == isize::MAX {
            self.anchor = None;
            return;
        }
        let Some((mut i, mut byte)) = self.position() else {
            return;
        };
        for _ in 0..n.unsigned_abs() {
            if n > 0 && byte == self.lines[i].text.len() {
                if i + 1 == self.lines.len() {
                    break;
                }
                i += 1;
                byte = 0;
            }
            let line = &self.lines[i];
            let cells = width(line.role, line.language.is_some(), w, ascii);
            if n < 0 {
                let start = *breaks(
                    &line.text[..byte],
                    cells,
                    ascii,
                    line.role == Role::Assistant && line.language.is_none(),
                )
                .last()
                .unwrap();
                if start > 0 {
                    byte = start
                } else if i > 0 {
                    i -= 1;
                    byte = self.lines[i].text.len()
                } else {
                    break;
                }
            } else {
                byte += breaks(
                    &line.text[byte..],
                    cells,
                    ascii,
                    line.role == Role::Assistant && line.language.is_none(),
                )
                .get(1)
                .copied()
                .unwrap_or(line.text.len() - byte);
            }
        }
        let line = &self.lines[i];
        self.anchor =
            (i + 1 != self.lines.len() || byte != line.text.len()).then_some((line.id, byte));
    }

    pub fn view(&self, w: usize, h: usize, ascii: bool) -> Vec<Row> {
        self.layout(w, h, ascii, false)
    }

    pub fn layout(&self, w: usize, h: usize, ascii: bool, styled: bool) -> Vec<Row> {
        let Some((i, byte)) = self.position() else {
            return vec![];
        };
        let mut history = vec![];
        let mut cursor = i + 1;
        let mut fold = None;
        while cursor > 0 {
            cursor -= 1;
            let j = cursor;
            if history.len() >= h {
                break;
            }
            let line = &self.lines[j];
            if styled
                && self.anchor.is_none()
                && self.active.is_some()
                && matches!(line.role, Role::Welcome | Role::AutoSave | Role::Storage)
            {
                continue;
            }
            // Fold only a previous, closed, contiguous fence in follow mode.
            // A manual scroll always uses the original source positions.
            if styled
                && self.anchor.is_none()
                && line.fence
                && line.number > 9
                && self.active.as_ref().is_some_and(|p| p.block > line.id)
                && let Some(start) = j.checked_sub(line.number)
                && self.lines[start].fence
                && self.lines[start].block == line.block
            {
                fold = Some((j - 3, start, line.number - 1));
            }
            let end = if i == j { byte } else { line.text.len() };
            if h >= 18 && line.role.user() && j < i && self.lines[j + 1].block != line.block {
                history.push(Row::plain(Role::Plain, String::new()));
            }
            history.extend(rows(line, end, w, ascii, h - history.len()));
            if styled
                && i == j
                && line.text.is_empty()
                && let Some(last) = history.last_mut()
            {
                last.number = None;
            }
            if let Some((tail, start, count)) = fold
                && j == tail
                && history.len() < h
            {
                let mut header = Row::plain(
                    Role::Plain,
                    self.lines[start].language.clone().unwrap_or_default(),
                );
                header.code = true;
                header.heading = Some(count);
                history.push(header);
                cursor = start;
                fold = None;
            }
            if history.len() < h && line.role.user() && line.block == line.id && j > 0 && h >= 10 {
                history.push(Row::plain(Role::Plain, String::new()));
            }
        }
        if styled
            && self.anchor.is_none()
            && history
                .last()
                .is_some_and(|r| r.block == 0 && r.text.is_empty())
        {
            history.pop();
        }
        let mut pins = vec![];
        if self.anchor.is_none() {
            for (p, role) in [
                (&self.active, Role::User),
                (&self.correction, Role::Correction),
            ] {
                let Some(p) = p else { continue };
                let remaining = h.saturating_sub(pins.len());
                if remaining == 0 {
                    break;
                }
                if history
                    .iter()
                    .take(remaining)
                    .any(|r| r.block == p.block && r.first)
                {
                    continue;
                }
                let limit = if h <= 9 || w < 60 || role == Role::Correction {
                    1
                } else {
                    3
                };
                pins.extend(pin(p, role, w, limit.min(remaining), ascii));
                history.retain(|r| r.block != p.block);
            }
        }
        if !pins.is_empty() && h >= 18 && !history.iter().any(|r| r.role.user()) {
            pins.push(Row::plain(Role::Plain, String::new()));
        }
        history.truncate(h - pins.len());
        // Keep the fence language visible when its opening row scrolled out.
        if self.anchor.is_none()
            && history.len() >= 7
            && let Some(lang) = history.last().and_then(|r| r.language.as_ref())
        {
            let text = if styled {
                lang.clone()
            } else {
                display_text(&format!("{lang}  ·  continued"), ascii)
            };
            let mut heading = Row::plain(Role::Plain, text);
            heading.code = true;
            heading.label = "  ".into();
            history.truncate(h - pins.len() - 1);
            heading.language = Some(heading.text.clone());
            heading.heading = history
                .last()
                .and_then(|r| r.number)
                .map(|n| n.saturating_sub(1))
                .or(Some(0));
            history.push(heading);
        }
        pins.extend(history.into_iter().rev());
        pins
    }
}
