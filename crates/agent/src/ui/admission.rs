//! Route terminal input before consuming a draft or interrupting a turn.
use super::menu::ACTIONS;
use super::*;

const LIMIT: usize = 32;
const FULL: &str = "Queue full. Edit /queue via Ctrl+P";

pub(super) enum Placement {
    Back,
    Correction,
    Review,
}

pub(super) fn private_command(line: &str) -> bool {
    let mut fields = line.split_whitespace();
    fields.next() == Some("/mcp")
        && matches!(
            fields.next(),
            Some("call" | "allow" | "project" | "session")
        )
}

impl Ui {
    fn full(&self) -> bool {
        let limit = LIMIT;
        #[cfg(test)]
        let limit = self.queue_limit.unwrap_or(limit);
        self.queue.len() >= limit
    }

    pub(super) fn enqueue(&mut self, line: &str, placement: Placement) -> bool {
        if self.full() {
            self.notice = FULL.into();
            return false;
        }
        let id = self.pending.next();
        match placement {
            Placement::Correction => {
                self.queue.push_front(pending::Queued {
                    id,
                    text: format!("/run Correction: {line}"),
                });
                self.stop = true;
                self.notice = "Correction first after stop".into();
            }
            Placement::Review => self.queue.push_front(pending::Queued {
                id,
                text: line.into(),
            }),
            Placement::Back => {
                if self.running {
                    self.notice = "Queued after active turn".into();
                }
                self.queue.push_back(pending::Queued {
                    id,
                    text: line.into(),
                });
            }
        }
        true
    }

    pub(super) fn open_queue(&mut self) {
        if self.notice == FULL && !self.full() {
            self.notice = "Queue edited".into();
        }
        let mut rows: Vec<_> = self
            .queue
            .iter()
            .map(|q| (public(&q.text).to_owned(), q.text.clone()))
            .collect();
        rows.extend(
            self.pending
                .live
                .iter()
                .map(|r| (format!("{} · {}", r.label, public(&r.text)), String::new())),
        );
        self.open("Queue · Del remove · Left/Right move", rows);
    }

    pub(super) fn clear_queue(&mut self) {
        self.queue.clear();
        if self.panel.starts_with("Queue") {
            self.open_queue();
        }
    }

    pub(super) fn send(&mut self, correct: bool) {
        let line = std::mem::take(&mut self.draft);
        if !self.submit(&line, correct) {
            self.draft = line;
            return;
        }
        self.pos = 0;
        self.browsing = None;
        self.undo.clear();
        if !private_command(&line) && self.live_input.is_none() {
            if self.history.len() >= 256 {
                self.history.pop_front();
            }
            self.history.push_back(line);
        }
    }

    pub(super) fn submit(&mut self, line: &str, correct: bool) -> bool {
        if line.trim().is_empty() {
            return false;
        }
        if correct && chat::command_line(line) {
            self.notice = "Use Enter for commands. Draft kept.".into();
            return false;
        }
        if !self.route(line, correct) {
            return false;
        }
        if let Some((_, key)) = ACTIONS
            .iter()
            .find(|(_, key)| line == *key || (key.ends_with(' ') && line.starts_with(*key)))
        {
            self.recent.retain(|s| s != key);
            self.recent.push_front((*key).into());
            self.recent.truncate(5);
        }
        true
    }

    fn route(&mut self, line: &str, correct: bool) -> bool {
        if line.trim() == "/queue" {
            self.open_queue();
            return true;
        }
        if let Some(accepted) = self.submit_live(line, correct) {
            return accepted;
        }
        if self.local_panel(line) {
            return true;
        }
        if (self.running || !self.queue.is_empty())
            && matches!(
                line.split_whitespace().next(),
                Some("/session" | "/new" | "/switch" | "/fork" | "/restore")
            )
        {
            self.notice = "Finish queued work before switching history".into();
            return false;
        }
        let placement = if self.running && correct {
            Placement::Correction
        } else {
            Placement::Back
        };
        self.enqueue(line, placement)
    }

    fn local_panel(&mut self, line: &str) -> bool {
        if let Some(role) = line.strip_prefix("/role ")
            && self.roles.get(role).is_some()
        {
            self.show_dashboard(dashboard::View::Role(role.to_owned()));
            return true;
        }
        if self.busy(line) {
            return true;
        }
        if line == "/copy" {
            self.open(
                "Copy · select answer in terminal",
                render::wrap(&clean(&self.answer), self.w.saturating_sub(2).max(1))
                    .into_iter()
                    .map(|line| (line, String::new()))
                    .collect(),
            );
            return true;
        }
        if line == "/engine" {
            self.engine();
            return true;
        }
        if line == "/history" {
            self.open(
                "History",
                self.history
                    .iter()
                    .rev()
                    .map(|s| (s.clone(), s.clone()))
                    .collect(),
            );
            return true;
        }
        if line == "/tools" {
            self.open(
                "Tool results",
                self.tools
                    .iter()
                    .rev()
                    .map(|s| {
                        let (name, body) = s.split_once('\n').unwrap_or((s, ""));
                        (
                            format!("{name} · {} bytes · Enter to expand", body.len()),
                            s.clone(),
                        )
                    })
                    .collect(),
            );
            return true;
        }
        false
    }

    // None leaves the line to the terminal. A refusal must never fall back to a new turn.
    fn submit_live(&mut self, line: &str, correct: bool) -> Option<bool> {
        let tx = self.live_input.as_ref()?;
        let cmd = line.split_whitespace().next().unwrap_or("");
        if chat::command_line(line)
            && !matches!(
                cmd,
                "/btw"
                    | "/model-switch"
                    | "/steer"
                    | "/append"
                    | "/status"
                    | "/stop"
                    | "/cancel"
                    | "/side-cancel"
                    | "/pin"
                    | "/pin-id"
                    | "/unpin"
                    | "/unpin-id"
                    | "/proceed"
                    | "/before"
                    | "/live-plan"
                    | "/withdraw"
                    | "/queue"
            )
        {
            return None;
        }
        let text = if correct {
            format!("/steer {line}")
        } else {
            line.to_string()
        };
        if self.full() && live::adds_work(&text) {
            self.notice = FULL.into();
            return Some(false);
        }
        if tx.try_send(Ok(text)).is_err() {
            self.notice = "Live inbox unavailable. Draft kept.".into();
            return Some(false);
        }
        if matches!(line.trim(), "/stop" | "/cancel") {
            self.clear_queue();
        }
        self.pending.sent(line);
        self.notice = "Received".into();
        Some(true)
    }
}

pub(super) fn public(line: &str) -> &str {
    if private_command(line) {
        "/mcp [arguments hidden]"
    } else {
        line
    }
}
