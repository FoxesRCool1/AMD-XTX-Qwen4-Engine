use super::*;
use admission::public;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Queued {
    pub id: u64,
    pub text: String,
}

pub(super) struct Receipt {
    id: u64,
    message: Option<u64>,
    step: Option<u64>,
    pub text: String,
    pub label: &'static str,
}

#[derive(Default)]
pub(super) struct Pending {
    serial: u64,
    pub live: VecDeque<Receipt>,
}
impl Pending {
    pub fn next(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }
    pub fn sent(&mut self, text: &str) {
        let id = self.next();
        self.live.push_back(Receipt {
            id,
            message: None,
            step: None,
            text: text.into(),
            label: "SENT",
        });
    }
}

impl Ui {
    pub fn wait_count(&self) -> usize {
        self.queue.len()
            + self
                .pending
                .live
                .iter()
                .filter(|r| r.label == "WAITING")
                .count()
    }
    pub fn pending_text(&self) -> Option<(&str, String)> {
        let local = self
            .queue
            .iter()
            .map(|q| (q.id, "WAITING", q.text.as_str()));
        let live = self
            .pending
            .live
            .iter()
            .map(|q| (q.id, q.label, q.text.as_str()));
        let (_, label, text) = local.chain(live).max_by_key(|r| r.0)?;
        Some((label, transcript::compact(public(text)).replace('\n', " ")))
    }

    pub fn waiting(&self) -> Option<String> {
        let (label, text) = self.pending_text()?;
        let count = self.wait_count();
        let badge = if count == 0 {
            String::new()
        } else if self.w < 80 {
            format!(" {count}")
        } else {
            format!(" {count} in /queue")
        };
        Some(format!("{label}{badge}   {text}"))
    }

    fn recover_input(&mut self, text: String) {
        // Never merge a refused instruction with the next keystrokes.
        if !private_command(&text) {
            self.history.push_back(text);
            if self.history.len() > 256 {
                self.history.pop_front();
            }
            self.notice = "Input not applied. Up to recover".into();
        }
    }

    pub fn settle_input(&mut self) {
        while let Some(r) = self.pending.live.pop_front() {
            if r.message.is_none() {
                self.recover_input(r.text);
            }
        }
        if self.panel.starts_with("Queue") {
            self.refresh_queue();
        }
    }
    fn refresh_queue(&mut self) {
        let selected = self.selected;
        self.open_queue();
        self.selected = selected.min(self.items.len().saturating_sub(1));
    }

    pub fn live_notice(&mut self, d: &Value) {
        let id = d["id"].as_u64().unwrap_or_default();
        let state = d["state"].as_str().unwrap_or("");
        let text = d["text"].as_str().unwrap_or("");
        let failed = matches!(state, "refused" | "clarify" | "shadow" | "side_failed");
        self.log.add(
            if failed { Role::Error } else { Role::Status },
            &format!("#{id} {text}"),
        );
        let live = &mut self.pending.live;
        if state == "stopped" {
            live.clear();
        }
        if matches!(state, "side_done" | "side_failed" | "cancelled") {
            self.log.end(Role::Side);
        }
        if let Some(index) = live.iter().position(|q| q.message == Some(id)) {
            if matches!(state, "started" | "applied" | "switched" | "refused") {
                let item = live.remove(index).unwrap();
                match state {
                    "started" => self.begin(&item.text),
                    "applied" => self.log.add(Role::Correction, &item.text),
                    "refused" => self.recover_input(item.text),
                    _ => {}
                }
            }
        } else if !matches!(
            state,
            "started"
                | "settled"
                | "applied"
                | "side_done"
                | "side_failed"
                | "stopped"
                | "switched"
        ) && d["receipt"].is_u64()
            && let Some(i) = live.iter().position(|r| r.message.is_none())
        {
            // Compound status + instruction: keep the receipt until its last part.
            if id == d["last"] || failed {
                let mut item = live.remove(i).unwrap();
                item.message = Some(id);
                match state {
                    "pending" if d["step"].is_u64() => {
                        item.step = d["step"].as_u64();
                        item.label = match d["kind"].as_str() {
                            Some("steer") => "CORRECTION PENDING",
                            Some("pin") => "PIN PENDING",
                            _ => "WAITING",
                        };
                        live.insert(i, item);
                    }
                    "switch_pending" => {
                        item.label = "SWITCH PENDING";
                        live.insert(i, item);
                    }
                    "cancelled" => {
                        if let Some(n) = item
                            .text
                            .trim()
                            .strip_prefix("/withdraw ")
                            .and_then(|n| n.parse::<u64>().ok())
                        {
                            live.retain(|r| r.step != Some(n));
                        }
                    }
                    "side" => self.log.add(Role::Question, &item.text),
                    _ if failed => self.recover_input(item.text),
                    _ => {}
                }
            }
        }
        if self.panel.starts_with("Queue") {
            self.refresh_queue();
        }
    }
}
