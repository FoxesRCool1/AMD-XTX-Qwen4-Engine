use super::*;
impl Ui {
    pub(super) fn sync(&mut self, chat: &Chat) {
        if self.session != chat.db.session_name() {
            self.drafts
                .insert(self.session.clone(), std::mem::take(&mut self.draft));
            self.session = chat.db.session_name().to_owned();
            self.draft = self.drafts.remove(&self.session).unwrap_or_default();
            self.pos = self.draft.len();
            self.undo.clear();
            self.history.clear();
            self.browsing = None;
            self.recent.clear();
            self.reload(chat);
        } else if self.branch != chat.db.branch {
            self.reload(chat);
        }
        self.private = chat.db.obj.0.parent().unwrap().to_path_buf();
        self.answer = chat
            .s
            .messages
            .iter()
            .rev()
            .find(|m| m["role"] == "assistant" && m["tool_calls"].is_null())
            .and_then(|m| m["content"].as_str())
            .unwrap_or_default()
            .into();
        self.identity = chat.db.id.clone();
        self.rev = chat.db.head;
        self.branch = chat.db.branch.clone();
        self.context = chat.s.context.clone();
        if self.context["last_completion"].is_object() {
            self.metrics = self.context["last_completion"].clone();
        } else if self.context["occupied"].is_null() {
            self.metrics = Value::Null;
        }
        self.values = Some(control::Values::read(&chat.opts));
        self.config = chat.engine.config.clone();
        self.generated = chat.s.counters.generated;
        self.trust = chat.opts.policy.trust;
        self.can_undo_settings = chat.engine.last.is_some();
        self.role_budget = chat.opts.tokens >= 10 && chat.opts.rounds >= 10;
        self.checks = chat.opts.policy.check.is_some();
        self.edits = chat.opts.policy.edit;
        self.native = chat.backend.is_native();
        self.files = chat.s.tree.keys().cloned().collect();
        self.dirty = true;
    }
    pub(super) fn reload(&mut self, chat: &Chat) {
        self.pending_review = None;
        self.roles = Value::Null;
        self.metrics = Value::Null;
        self.readback = Value::Null;
        self.decode_history.clear();
        self.tools.clear();
        self.last_mcp_error = None;
        self.close_panel();
        self.log = Log::default();
        for m in &chat.s.messages {
            let prefix = match m["role"].as_str() {
                Some("user") => "> ",
                Some("assistant") => "  ",
                _ => continue,
            };
            if let Some(text) = m["content"].as_str() {
                self.log.add(prefix, text);
            }
        }
    }
    pub(super) fn submit_live(&mut self, line: &str, correct: bool) -> bool {
        let Some(tx) = self.live_input.as_ref() else {
            return false;
        };
        let cmd = line.split_whitespace().next().unwrap_or("");
        if chat::command_line(line)
            && !matches!(
                cmd,
                "/btw"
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
            || line == "/queue"
        {
            return false;
        }
        let text = if correct {
            format!("/steer {line}")
        } else {
            line.to_string()
        };
        if tx.try_send(Ok(text)).is_err() {
            self.replace(line.to_string());
            self.notice = "Live inbox full. Draft kept.".into();
        } else {
            if matches!(line, "/stop" | "/cancel") {
                self.queue.clear();
            }
            self.notice = "Received".into();
        }
        self.dirty = true;
        true
    }
    pub(super) fn receive(&mut self, e: Value) {
        if e["branch"]
            .as_str()
            .is_some_and(|b| b != self.branch && !b.starts_with("role-"))
            || e["revision"] != self.rev
            || e["session"].as_str().is_some_and(|id| id != self.identity)
        {
            return;
        }
        let seq = e["seq"].as_u64().unwrap_or_default();
        if seq <= self.seq {
            return;
        }
        if seq != self.seq + 1 {
            self.notice = "Event gap. Reloading history after turn".into();
            self.seq = u64::MAX;
            return;
        }
        self.seq = seq;
        let d = &e["data"];
        if let Some(role) = e["branch"].as_str().filter(|b| b.starts_with("role-")) {
            self.roles[role]["activity"] = e["event"].clone();
            let lane = &mut self.roles[role];
            if e["event"] == "request" {
                lane["request"] = d.clone();
                lane["task"] = json!(match d["role"].as_str() {
                    Some("P") => "contract and integration",
                    Some("A") => "implementation",
                    Some("B") => "independent regression",
                    Some("C") => "candidate review",
                    _ => "worker",
                });
                self.notice = format!("Generating · {role} · Esc stop");
            }
            if e["event"] == "usage" {
                lane["usage"] = d.clone();
                lane["generated"] = json!(
                    lane["generated"].as_u64().unwrap_or_default()
                        + d["output"].as_u64().unwrap_or_default()
                );
            }
            if e["event"] == "text" {
                let mut value = lane["output"]
                    .take()
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                value.push_str(d.as_str().unwrap_or_default());
                lane["output"] = json!(tail(&value, 16384));
            }
            if e["event"] == "tool_end" {
                lane["last_tool"] = d.clone();
            }
            self.dirty = true;
            return;
        }
        match e["event"].as_str().unwrap_or("") {
            "request" => {
                self.context = d.clone();
                self.main_stream = false;
                self.streamed = false;
                self.notice = format!(
                    "Generating · {} · Esc stop",
                    e["branch"].as_str().unwrap_or("-")
                );
            }
            "live" => {
                self.log.add(
                    "· ",
                    &format!("#{} {}", d["id"], d["text"].as_str().unwrap_or("")),
                );
                self.side_stream = false;
                self.streamed = false;
            }
            "side_text" => {
                if !self.side_stream {
                    self.log.add("Side › ", "");
                }
                self.log.append(d.as_str().unwrap_or(""));
                self.side_stream = true;
                self.streamed = false;
            }
            "text" => {
                self.side_stream = false;
                let text = d.as_str().unwrap_or("");
                if !self.streamed {
                    self.log.add("  ", "");
                }
                self.log.append(text);
                self.main_stream = true;
                self.streamed = true;
            }
            "usage" => {
                if let Some(rate) = d["decode"].as_f64().filter(|n| n.is_finite() && *n >= 0.) {
                    self.decode_history.push_back(rate);
                    if self.decode_history.len() > 24 {
                        self.decode_history.pop_front();
                    }
                }
                self.metrics = d.clone();
            }
            "tool_start" => self.notice = format!("Tool {}", d["name"]),
            "tool_end" => {
                let name = d["name"].as_str().unwrap_or("tool");
                self.log.add("~ ", &format!("{name} [Ctrl+O details]"));
                self.tools.push(format!(
                    "{name}\n{}",
                    serde_json::to_string_pretty(&d["output"]).unwrap_or_default()
                ));
                if self.tools.len() > 32 {
                    self.tools.remove(0);
                }
            }
            _ => {}
        }
        self.dirty = true;
    }
    pub(super) fn browse(&mut self, older: bool) {
        let n = self.history.len();
        if n == 0 || (!older && self.browsing.is_none()) {
            return;
        }
        let (index, _, _) = self
            .browsing
            .get_or_insert_with(|| (n, self.draft.clone(), self.pos));
        *index = if older {
            index.saturating_sub(1)
        } else {
            *index + 1
        };
        if let Some(line) = self.history.get(*index) {
            self.replace(line.clone());
        } else if let Some((_, draft, pos)) = self.browsing.take() {
            self.draft = draft;
            self.pos = pos;
        }
    }

    pub(super) fn show_review(&mut self) {
        if self.panel.is_empty()
            && let Some(review) = self.pending_review.take()
        {
            self.panel_result("", &review);
        }
    }

    pub(super) fn finish(&mut self, line: &str, r: Result<Value>) {
        self.running = false;
        self.started = None;
        self.stop = false;
        self.notice = "Ready".into();
        match r {
            Ok(data) => {
                if data.get("confirmed").is_some() {
                    self.readback = data["readback"].clone();
                }
                if data["report"]["workflow"].is_i64() {
                    self.roles["last_review"] = json!({"width":data["report"]["width"],"final":data["report"]["final"],
                    "aggregate_tok_s":data["report"]["aggregate_tok_s"],"wall_ms":data["report"]["wall_ms"]});
                    self.streamed = false;
                }
                if data["control_review"].is_object() {
                    self.pending_review = Some(data["control_review"].clone());
                    self.show_review();
                }
                if let Some(error) = data["control_review_error"].as_str() {
                    self.log
                        .add("! ", &format!("Settings review failed · {error}"));
                }
                if self.panel_result(line, &data) {
                    self.dirty = true;
                    return;
                }
                if let Some(state) = data["live"]["outcome"].as_str() {
                    self.log
                        .add("· ", &format!("Job {} · {state}", data["live"]["job"]));
                }
                if let Some(a) = data["answer"].as_str() {
                    if !(self.main_stream || line.starts_with("/btw ") && self.side_stream) {
                        self.log.add("  ", a);
                    }
                    let status = &data["status"];
                    self.log.add(
                        "+ ",
                        &format!(
                            "Turn finished · {}",
                            status["result"].as_str().unwrap_or("side question")
                        ),
                    );
                } else if let Some(diff) = data["diff"].as_str() {
                    self.log.add(
                        "  ",
                        if diff.is_empty() {
                            "No isolated changes"
                        } else {
                            diff
                        },
                    );
                } else if let Some(confirm) = data["confirmed"].as_str() {
                    self.log.add(
                        "+ ",
                        &format!("{} · next request {}", confirm, data["next_request"]),
                    );
                } else {
                    self.log.add(
                        "  ",
                        &serde_json::to_string_pretty(&data).unwrap_or_default(),
                    );
                }
            }
            Err(e) => {
                if line == "/mcp" || line.starts_with("/mcp ") {
                    self.last_mcp_error = Some(clean(&e.to_string()));
                }
                if line.starts_with("/swarm ")
                    || line.starts_with("/swarm2 ")
                    || self.values.as_ref().is_some_and(|v| v.settings.swarm)
                        && !chat::command_line(line)
                {
                    self.roles["error"] = json!(e.to_string());
                }
                self.log.add("! ", &format!("{e:#}"))
            }
        }
        self.side_stream = false;
        self.main_stream = false;
        self.streamed = false;
        self.dirty = true;
    }
}
