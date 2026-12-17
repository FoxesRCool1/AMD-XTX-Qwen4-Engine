use super::*;
pub(super) const ACTIONS: &[(&str, &str)] = &[
    ("Engine settings F5 Leistung effort", "/engine"),
    ("Status speed metrics F7", "/status"),
    ("Sessions history F2", "/sessions"),
    ("Context usage F3", "/context"),
    ("Swarm agents F4", "/swarm"),
    ("Tools results Ctrl+O", "/tools"),
    ("Queue edit tasks", "/queue"),
    ("History search Ctrl+R", "/history"),
    ("Skills extensions F6", "/skills"),
    ("MCP servers", "/mcp"),
    ("Permissions approvals", "/permissions"),
    ("New session", "/new "),
    ("Rename session", "/rename "),
    ("Resume unfinished", "/resume"),
    ("Clear conversation", "/clear"),
    ("Side question", "/btw "),
    ("Model local", "/model"),
    ("Switch model · preview port", "/model-switch "),
    ("Effort thinking", "/effort "),
    ("Profile mode", "/profile"),
    ("Compact history", "/compact"),
    ("Read-only plan", "/plan "),
    ("Review changes", "/review "),
    ("Diff isolated changes", "/diff"),
    ("Undo preview", "/undo"),
    ("Check tests", "/check"),
    ("Attach file", "/attach "),
    ("Correct now Alt+Enter", "/correct-now"),
    ("Copy last answer", "/copy"),
    ("Snapshot history", "/snapshot"),
    ("Attachments and removal", "/attachments"),
    ("Help shortcuts", "/help"),
    ("Fork session branch", "/fork "),
    ("Restore on current branch", "/restore "),
    ("Engine capabilities", "/engine capabilities"),
    ("Switch branch", "/switch "),
    ("Inspect branch history", "/tree"),
    ("Recall archive", "/recall"),
    ("Protect instruction", "/pin "),
    ("Remove protection", "/unpin "),
    ("Manage tool results", "/context results"),
    ("Refresh engine", "/engine refresh"),
    ("Undo engine settings", "/engine undo"),
    ("Clear extensions", "/skills off"),
    ("Sleep native worker", "/sleep"),
    ("Resume native worker", "/wake"),
    ("Open session by name", "/session "),
    ("Session search", "/sessions "),
    ("Submit draft", "/submit"),
    ("Prepare draft", "/draft "),
    ("Inspect revision diff", "/diff "),
    ("Pick isolated change", "/pick "),
    ("Merge isolated branch", "/merge "),
    ("Delegate a reviewed task", "/swarm "),
    ("Request paired lanes", "/swarm2 "),
    ("Preview settings", "/engine plan "),
    ("Inspect tool server", "/mcp inspect "),
    ("Read tool result", "/mcp read "),
    ("Select tool schema", "/mcp load "),
    ("Release tool schema", "/mcp unload "),
    ("Revoke tool permission", "/mcp deny "),
    ("Enable skill mentions", "/skills auto"),
    ("Quit", "/quit"),
];
impl Ui {
    pub(super) fn palette(&mut self) {
        let mut choices = vec![];
        for &(title, action) in ACTIONS {
            let reason = match action {
                "/engine undo" if !self.can_undo_settings => Some("no previous settings"),
                "/swarm " | "/swarm2 " if !(self.edits && self.checks && self.role_budget) => {
                    Some("needs edit, check and role budget")
                }
                "/check" if !self.checks => Some("needs --check"),
                "/undo" if !self.edits => Some("needs isolated-edit"),
                "/sleep" | "/wake" if !self.native => Some("needs private native worker"),
                "/correct-now" if !self.running => Some("no active turn"),
                "/copy" if self.answer.is_empty() => Some("no answer yet"),
                _ => None,
            };
            let scope = match action {
                "/check" | "/undo" | "/diff" | "/diff " | "/merge " | "/pick " => "snapshot",
                "/sleep" | "/wake" => "worker",
                "/correct-now" | "/btw " | "/plan " | "/review " | "/swarm " | "/swarm2 " => "turn",
                _ => "session",
            };
            let mut label = format!("{title}   {action} · {scope}");
            let key = if let Some(reason) = reason {
                label.push_str(&format!(" [disabled: {reason}]"));
                String::new()
            } else {
                action.into()
            };
            choices.push((label, key));
        }
        choices.sort_by_key(|(_, key)| {
            self.recent
                .iter()
                .position(|k| k == key)
                .unwrap_or(usize::MAX)
        });
        self.open("Actions", choices);
    }
    pub(super) fn numeric(&mut self, k: KeyEvent) {
        match k.code {
            K::Esc => {
                self.panel.clear();
                self.number.clear();
            }
            K::Backspace => {
                self.number.pop();
            }
            K::Char(c) if self.number.len() < 12 && (c.is_ascii_digit() || c == '.') => {
                self.number.push(c)
            }
            K::Enter if !self.number.is_empty() => {
                let field = self.panel.trim_start_matches("Set ");
                let line = format!("/engine plan {field}={}", self.number);
                if self.submit(&line, false) {
                    self.number.clear();
                    self.close_panel();
                }
                return;
            }
            _ => {}
        }
        self.items = vec![(
            format!("{}|   Type a value and press Enter to preview", self.number),
            String::new(),
        )];
    }
}
