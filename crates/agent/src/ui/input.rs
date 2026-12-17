use super::*;

use super::menu::ACTIONS;
impl Ui {
    pub(super) fn replace(&mut self, text: String) {
        self.pos = text.len();
        self.draft = text;
        self.dirty = true;
    }
    pub(super) fn save(&mut self) {
        self.browsing = None;
        if self.undo.len() >= 64 {
            self.undo.pop_front();
        }
        self.undo.push_back((self.draft.clone(), self.pos));
    }
    pub fn insert(&mut self, s: &str) {
        if self.draft.len() + s.len() > 1 << 20 {
            self.notice = "Input limit 1 MiB".into();
            self.dirty = true;
            return;
        }
        self.save();
        self.draft.insert_str(self.pos, s);
        self.pos += s.len();
        self.dirty = true;
    }
    pub fn matches(&self) -> Vec<&(String, String)> {
        let filter = self.filter.to_lowercase();
        self.items
            .iter()
            .filter(|(label, id)| label.to_lowercase().contains(&filter) || id.contains(&filter))
            .collect()
    }
    pub(super) fn close_panel(&mut self) {
        self.panel.clear();
        self.engine_tab = None;
        self.dashboard = None;
    }
    pub(super) fn open(&mut self, title: &str, items: Vec<(String, String)>) {
        self.close_panel();
        self.panel = title.into();
        self.items = items;
        self.selected = 0;
        self.filter.clear();
        self.dirty = true;
    }
    pub(super) fn submit(&mut self, line: String, correct: bool) {
        if line.trim().is_empty() {
            return;
        }
        if self.queue.len() >= 32 {
            self.notice = "Queue full, edit /queue".into();
            return;
        }
        if let Some((_, key)) = ACTIONS
            .iter()
            .find(|(_, key)| line == *key || (key.ends_with(' ') && line.starts_with(*key)))
        {
            self.recent.retain(|s| s != key);
            self.recent.push_front((*key).into());
            self.recent.truncate(5);
        }
        if let Some(role) = line.strip_prefix("/role ")
            && self.roles.get(role).is_some()
        {
            self.show_dashboard(dashboard::View::Role(role.to_owned()));
            return;
        }
        if self.submit_live(&line, correct) || self.busy(&line) {
            return;
        }
        if line == "/copy" {
            self.open(
                "Copy · select answer in terminal",
                render::wrap(&clean(&self.answer), self.w.saturating_sub(2).max(1))
                    .into_iter()
                    .map(|line| (line, String::new()))
                    .collect(),
            );
            return;
        }
        if line == "/engine" {
            self.engine();
            return;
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
            return;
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
            return;
        }
        if line == "/queue" {
            self.open(
                "Queue · Del remove · Left/Right move",
                self.queue.iter().map(|s| (s.clone(), s.clone())).collect(),
            );
            return;
        }
        if (self.running || !self.queue.is_empty())
            && matches!(
                line.split_whitespace().next(),
                Some("/session" | "/new" | "/switch" | "/fork" | "/restore")
            )
        {
            self.notice =
                "Finish queued work before switching history. Ctrl+R recalls this command".into();
            return;
        }
        if self.running && correct && !chat::command_line(&line) {
            self.queue.push_front(format!("/run Correction: {line}"));
            self.stop = true;
            self.notice = "Correction first after stop".into();
        } else {
            if self.running {
                self.notice = "Queued after active turn".into();
            }
            self.queue.push_back(line);
        }
    }
    fn send(&mut self, correct: bool) {
        if self.panel.starts_with("Queue") || self.queue.len() >= 32 {
            self.notice = "Queue full".into();
            return;
        }
        if correct && chat::command_line(&self.draft) {
            self.notice = "Use Enter for commands. Draft kept.".into();
            return;
        }
        self.browsing = None;
        let line = std::mem::take(&mut self.draft);
        self.pos = 0;
        self.undo.clear();
        if self.history.len() >= 256 {
            self.history.pop_front();
        }
        if !line.is_empty() && !private_command(&line) && self.live_input.is_none() {
            self.history.push_back(line.clone());
        }
        self.submit(line, correct);
    }
    fn dialog(&mut self, mut k: KeyEvent) {
        if let Some(tab) = self.engine_tab
            && matches!(k.code, K::Left | K::Right)
        {
            self.switch_tab(tab + if k.code == K::Right { 1 } else { 4 });
            return;
        }
        if self.panel.starts_with("Set ") {
            self.numeric(k);
            return;
        }
        if self.panel.starts_with("Engine ·")
            && k.code == K::Char(' ')
            && self
                .matches()
                .get(self.selected)
                .is_some_and(|(_, a)| a.starts_with("/engine plan swarm="))
        {
            k.code = K::Enter;
        }
        let n = self.matches().len();
        if self.panel.starts_with("Queue") && matches!(k.code, K::Char(_)) {
            return;
        }
        let j = self.selected;
        match k.code {
            K::Esc => self.close_panel(),
            K::Down | K::Tab => self.selected = (j + 1) % n.max(1),
            K::Up | K::BackTab => self.selected = if j == 0 { n.saturating_sub(1) } else { j - 1 },
            K::PageDown => self.selected = (j + 10).min(n.saturating_sub(1)),
            K::PageUp => self.selected = j.saturating_sub(10),
            K::Backspace => {
                self.filter.pop();
                self.selected = 0;
            }
            K::Char(c) => {
                self.filter.push(c);
                self.selected = 0;
            }
            K::Delete | K::Left | K::Right
                if self.panel.starts_with("Queue")
                    && self.filter.is_empty()
                    && j < self.queue.len() =>
            {
                let to = if k.code == K::Left {
                    j.saturating_sub(1)
                } else {
                    (j + 1).min(n - 1)
                };
                if k.code == K::Delete {
                    self.queue.remove(j);
                } else {
                    self.queue.swap(j, to);
                }
                self.open(
                    "Queue · Del remove · Left/Right move",
                    self.queue.iter().map(|s| (s.clone(), s.clone())).collect(),
                );
                self.selected = to.min(self.queue.len().saturating_sub(1));
            }
            K::Enter => {
                if let Some((_, action)) = self.matches().get(j).copied().cloned() {
                    if action.is_empty() {
                        return;
                    }
                    let panel = std::mem::take(&mut self.panel);
                    self.close_panel();
                    if panel == "Tool results" {
                        // This is a captured result, never a command or draft.
                        let mut rows = vec![("Back to tool results".into(), "/tools".into())];
                        rows.extend(
                            render::wrap(&action, self.w.saturating_sub(4).max(1))
                                .into_iter()
                                .map(|s| (s, String::new())),
                        );
                        self.open("Tool output", rows);
                    } else if panel == "History" || panel.starts_with("Queue") {
                        if panel.starts_with("Queue") {
                            self.queue.remove(j);
                        }
                        self.save();
                        self.replace(action);
                    } else if panel == "Review change" {
                        self.queue.push_front(action);
                    } else if action == "/correct-now" {
                        self.send(true);
                    } else if panel.starts_with("Engine ·") && action.ends_with('=') {
                        self.open(
                            &format!(
                                "Set {}",
                                action.trim_start_matches("/engine ").trim_end_matches('=')
                            ),
                            vec![],
                        );
                        self.numeric(KeyEvent::new(K::Null, M::NONE));
                    } else if action.ends_with([' ', '=']) || action == "/attach @" {
                        self.save();
                        self.replace(action);
                    } else if let Some(s) = action.strip_prefix('@') {
                        self.insert(s);
                    } else {
                        self.submit(action, false);
                    }
                }
            }
            _ => {}
        }
    }
    pub fn key(&mut self, k: KeyEvent) -> Result<()> {
        self.dirty = true;
        let k = self.prefs.map(k);
        let ctrl = k.modifiers.contains(M::CONTROL);
        if ctrl && k.code == K::Char('c') {
            if self.running {
                self.stop = true;
            } else if self.draft.is_empty() && self.queue.is_empty() {
                self.quit = true;
            } else {
                self.notice = "Draft kept. Ctrl+U clears, Ctrl+Z restores".into();
            }
        } else if !self.panel.is_empty() {
            if !ctrl {
                self.dialog(k);
                self.show_review();
            }
        } else if ctrl {
            match k.code {
                K::Char('e') => {
                    if let Err(e) = self.editor() {
                        self.notice = e.to_string();
                    }
                }
                K::Char('5') => self.engine(),
                K::Char('j') => self.insert("\n"),
                K::Char('p') => self.palette(),
                K::Char('o') => self.submit("/tools".into(), false),
                K::Char('r') => self.submit("/history".into(), false),
                K::Char('u') => {
                    self.save();
                    self.replace(String::new());
                }
                K::Char('z') => {
                    self.browsing = None;
                    if let Some((s, p)) = self.undo.pop_back() {
                        self.draft = s;
                        self.pos = p;
                    }
                }
                K::Char('d') if !self.running && self.draft.is_empty() && self.queue.is_empty() => {
                    self.quit = true
                }
                _ => {}
            }
        } else {
            match k.code {
                K::Up | K::Down => self.browse(k.code == K::Up),
                K::F(5) => self.engine(),
                K::F(7) => self.submit("/status".into(), false),
                K::F(n @ (2 | 3 | 4 | 6)) => self.submit(
                    match n {
                        2 => "/sessions",
                        3 => "/context",
                        4 => "/swarm",
                        _ => "/skills",
                    }
                    .into(),
                    false,
                ),
                K::Esc if self.running => self.stop = true,
                K::PageUp => self.log.scroll(-8, self.w.saturating_sub(1).max(1)),
                K::PageDown => self.log.scroll(8, self.w.saturating_sub(1).max(1)),
                K::Home => self.pos = 0,
                K::End => {
                    self.pos = self.draft.len();
                    self.log.scroll(isize::MAX, self.w.saturating_sub(1).max(1));
                }
                K::Left => {
                    self.pos = self.draft[..self.pos]
                        .grapheme_indices(true)
                        .next_back()
                        .map_or(0, |p| p.0)
                }
                K::Right => {
                    self.pos += self.draft[self.pos..]
                        .graphemes(true)
                        .next()
                        .map_or(0, str::len)
                }
                K::Backspace if self.pos > 0 => {
                    self.save();
                    let p = self.draft[..self.pos]
                        .grapheme_indices(true)
                        .next_back()
                        .unwrap()
                        .0;
                    self.draft.drain(p..self.pos);
                    self.pos = p;
                }
                K::Delete if self.pos < self.draft.len() => {
                    self.save();
                    let end =
                        self.pos + self.draft[self.pos..].graphemes(true).next().unwrap().len();
                    self.draft.drain(self.pos..end);
                }
                K::Tab | K::BackTab => {
                    if let Some((_, q)) = self.draft[..self.pos].rsplit_once('@') {
                        self.open(
                            "Files",
                            self.files
                                .iter()
                                .filter(|p| p.starts_with(q))
                                .take(256)
                                .map(|p| (p.clone(), format!("@{}", &p[q.len()..])))
                                .collect(),
                        );
                    } else if let Some((_, id)) =
                        ACTIONS.iter().find(|(_, id)| id.starts_with(&self.draft))
                    {
                        self.save();
                        self.replace((*id).into());
                    }
                }
                K::Enter if k.modifiers.contains(M::SHIFT) => self.insert("\n"),
                K::Enter => self.send(k.modifiers.contains(M::ALT)),
                K::Char(c) if !c.is_control() => self.insert(&c.to_string()),
                _ => {}
            }
        }
        Ok(())
    }
}
