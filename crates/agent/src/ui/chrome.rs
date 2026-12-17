//! Truecolor conversation frame. Each region has a cell budget before painting.
use super::*;
use render::{clip, display_text};
use std::fmt::Write as _;
use style::Ink::*;

const ROSE: &str = "\x1b[1;38;2;255;98;122m";
const EDGE: &str = "\x1b[0;38;2;100;100;115;48;2;24;24;29m";
const LINE: &str = "\x1b[0;38;2;54;54;62;48;2;17;17;20m";
const PAPER: &str = "\x1b[0;38;2;239;239;245;48;2;17;17;20m";
const SUB: &str = "\x1b[0;38;2;172;172;188;48;2;17;17;20m";

fn plain(text: &str) -> String {
    display_text(text, false).replace('\n', " ")
}

fn fit(text: &str, w: usize) -> String {
    let text = plain(text);
    if text.width() <= w {
        text
    } else if w < 2 {
        clip(&text, w)
    } else {
        clip(&text, w - 1) + "…"
    }
}

fn pair(left: &str, right: &str, w: usize, color: &str) -> String {
    let left = fit(left, w);
    let room = w - left.width();
    let right = if right.width() + 2 <= room { right } else { "" };
    format!("{left}{}{color}{right}", " ".repeat(room - right.width()))
}

fn count(value: &Value) -> Option<String> {
    let n = value.as_u64()?;
    Some(if n >= 10000 {
        format!("{}k", n.saturating_add(500) / 1000)
    } else if n >= 1000 {
        format!("{:.1}k", n as f64 / 1000.)
    } else {
        n.to_string()
    })
}

impl Ui {
    pub(super) fn styled(&self) -> bool {
        self.truecolor
            && !self.mono
            && !self.ascii
            && !self.prefs.high_contrast
            && self.w >= 72
            && self.h >= 18
    }
    pub(super) fn viewport_width(&self) -> usize {
        self.w.saturating_sub(1 + usize::from(self.styled())).max(1)
    }
    fn engine_label(&self) -> String {
        let c = &self.config;
        let mut info = vec![];
        if self.prefs.show("model") {
            if c["estimated"] == true {
                info.push("REPLAY".to_owned());
            } else if let Some(model) = c["model_id"].as_str() {
                info.push(fit(model, 28));
            }
        }
        if self.prefs.show("context")
            && let Some(cap) = self
                .values
                .as_ref()
                .and_then(|v| v.settings.window)
                .map(Value::from)
                .as_ref()
                .and_then(count)
                .or_else(|| count(&self.context["window"]))
                .or_else(|| count(&c["seq_ctx"]))
        {
            let used = (!self.running)
                .then(|| count(&self.metrics["used"]))
                .flatten()
                .or_else(|| count(&self.context["input"]));
            info.push(used.map_or_else(|| format!("{cap} ctx"), |n| format!("{n} / {cap}")));
        }
        info.join("  ·  ")
    }
    fn masthead(&self, w: usize) -> String {
        let (state, ink) = if self.config.is_null() && !self.running {
            ("Disconnected", Warm)
        } else if self.running {
            ("Generating", Bad)
        } else {
            ("Ready", Good)
        };
        let model = self.engine_label();
        let metrics = if model.is_empty() {
            String::new()
        } else {
            format!("  ·  {model}")
        };
        let brand = "◆ CRIMSON";
        let room = w - brand.width() - state.width() - 4;
        let metrics = fit(&metrics, room.saturating_sub(18));
        let mut path = String::new();
        if self.prefs.show("path") {
            let home = std::env::var("HOME").unwrap_or_default();
            path = if !home.is_empty() && self.path.starts_with(&(home.clone() + "/")) {
                format!("~{}", &self.path[home.len()..])
            } else {
                self.path.clone()
            };
        }
        if self.prefs.show("git") {
            let branch = if self.git.is_empty() {
                &self.branch
            } else {
                &self.git
            };
            if !branch.is_empty() {
                if !path.is_empty() {
                    path.push_str("  ·  ");
                }
                path.push_str(branch);
            }
        }
        let path = fit(&path, room - metrics.width());
        let pad =
            " ".repeat(w - brand.width() - 2 - path.width() - state.width() - metrics.width());
        format!(
            "{ROSE}{brand}{SUB}  {path}{pad}{}{state}{SUB}{metrics}",
            self.ink(ink)
        )
    }

    fn activity(&self, w: usize) -> String {
        let elapsed = self
            .started
            .map(|s| format!(" for {} s", s.elapsed().as_secs()))
            .unwrap_or_default();
        let usual = self.notice.starts_with("Ready")
            || self.notice.starts_with("Generating ·")
            || matches!(
                self.notice.as_str(),
                "" | "Working · Esc stop" | "Queued after active turn"
            );
        let (mark, ink, message) = if !usual {
            ("◆", Warm, self.notice.clone())
        } else if self.log.anchor.is_some() {
            ("↑", Selected, "Reading history    End for latest".into())
        } else if self.running {
            ("●", Bad, format!("Generating{elapsed}    Esc stop"))
        } else if self.config.is_null() {
            (
                "◇",
                Warm,
                "Waiting for engine    ·    Reconnecting automatically".into(),
            )
        } else {
            (
                "✓",
                Good,
                format!("Ready    {} in /queue", self.wait_count()),
            )
        };
        let mut details = vec![];
        if self.autosave {
            details.push("Auto-save".into());
        }
        if self.prefs.show("slots")
            && w >= 120
            && let Some(n) = self.config["seqs"].as_u64()
        {
            details.push(format!("{n} slot{}", if n == 1 { "" } else { "s" }));
        }
        if self.prefs.show("probe")
            && let Some(s) = self.config["availability"]["state"].as_str()
            && !matches!(s, "unknown" | "loaded" | "ready")
        {
            details.push(format!("probe {}", fit(s, 20)));
        }
        if self.prefs.show("decode")
            && let Some(n) = self.metrics["decode"].as_f64()
        {
            details.push(format!("last {n:.1} tok/s"));
        }
        format!(
            "{}{mark}{SUB} {}",
            self.ink(ink),
            pair(&message, &details.join("    "), w - 2, SUB)
        )
    }

    fn keys(&self, w: usize) -> String {
        let mut session = format!("{} / {}", self.session, self.branch);
        if self.prefs.show("effort")
            && let Some(v) = &self.values
        {
            session += &format!("   ·   {}", v.effort);
        }
        let session = fit(&session, w / 3);
        let mut room = w - session.width();
        let mut out = String::new();
        if self.prefs.show("hint") {
            for (key, action) in [
                ("Enter", "send"),
                ("Ctrl+J", "newline"),
                ("Ctrl+P", "actions"),
                ("F5", "Engine"),
                ("Ctrl+O", "tools"),
            ] {
                let n = key.len() + action.len() + 4;
                if room < n {
                    break;
                }
                let _ = write!(out, "{PAPER}\x1b[1m{key}{SUB} {action}   ");
                room -= n;
            }
        }
        format!("{out}{SUB}{}{session}", " ".repeat(room))
    }

    fn waiting_band(&self, w: usize, label: &str, text: &str) -> String {
        let n = self.wait_count();
        let badge = if n == 0 {
            String::new()
        } else {
            format!("{n} in /queue  ")
        };
        let tag = format!("▌ ↳ {label}    ");
        let content = fit(text, w - tag.width() - badge.width() - 2);
        let message = pair(&content, &badge, w - tag.width(), "\x1b[38;2;175;175;190m");
        format!("{}{tag}\x1b[38;2;244;243;245m{message}", self.ink(Waiting))
    }

    pub(super) fn editor_line(
        &self,
        line: &str,
        w: usize,
        first: bool,
        cursor: Option<usize>,
    ) -> String {
        let pad = " ".repeat(w.saturating_sub(line.width()));
        let mut text = line.to_owned();
        if let Some(byte) = cursor
            && line.get(byte..).is_some_and(|s| s.starts_with('▊'))
        {
            text.replace_range(
                byte..byte + '▊'.len_utf8(),
                &format!("{ROSE}▊{}", self.ink(Editor)),
            );
        }
        if first {
            text.replace_range(..2, &format!("{ROSE}› {}", self.ink(Editor)));
        }
        format!("{EDGE}│{} {text}{pad} {EDGE}│", self.ink(Editor))
    }

    pub(super) fn conversation(&self, w: usize, h: usize) -> String {
        let mut frame = vec![self.masthead(w), format!("{LINE}{}", "─".repeat(w))];
        if h >= 26 {
            frame.push(String::new());
        }
        let mut bottom = vec![];
        if let Some((label, text)) = self.pending_text() {
            if h >= 32 {
                bottom.push(String::new());
                let band = format!("{}▌{}", self.ink(Waiting), " ".repeat(w - 1));
                bottom.push(band.clone());
                bottom.push(self.waiting_band(w, label, &text));
                bottom.push(band);
                bottom.push(String::new());
            } else {
                bottom.push(self.waiting_band(w, label, &text));
            }
        }
        bottom.push(self.activity(w));
        let rule = "─".repeat(w - 2);
        bottom.push(format!("{EDGE}┌{rule}┐"));
        bottom.extend(self.editor_rows(w - 4, h.saturating_sub(6)));
        bottom.push(format!("{EDGE}└{rule}┘"));
        bottom.push(self.keys(w));
        let body = h - frame.len() - bottom.len();
        if self.panel.is_empty() {
            self.transcript_rows(&mut frame, w, body);
        } else {
            frame.extend(self.panel_rows(w, body));
        }
        frame.resize(h - bottom.len(), String::new());
        frame.extend(bottom);
        let mut out = String::with_capacity(w.min(240) * h.min(120));
        for (i, row) in frame.into_iter().enumerate() {
            let _ = write!(out, "\x1b[{};1H{PAPER}\x1b[2K {row}\x1b[0m", i + 1);
        }
        out
    }
}
