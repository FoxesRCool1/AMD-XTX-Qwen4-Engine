use super::*;
use std::os::unix::fs::OpenOptionsExt;

impl Ui {
    pub fn panel_result(&mut self, line: &str, data: &Value) -> bool {
        if !self.panel.is_empty() && !data["confirm"].is_string() {
            return false;
        }
        let mut rows = vec![];
        let title = if let Some(action) = data["confirm"].as_str() {
            if ![
                "/engine confirm ",
                "/undo ",
                "/mcp start ",
                "/mcp reconnect ",
            ]
            .iter()
            .any(|prefix| action.starts_with(prefix))
            {
                return false;
            }
            // Keep the entire preview until the user cancels or admission succeeds.
            self.pending_review = Some(data.clone());
            if !self.panel.is_empty() {
                return true;
            }
            rows.push(("Cancel · keep current state".to_owned(), String::new()));
            rows.push(("Confirm exact preview".into(), action.to_owned()));
            "Review change"
        } else {
            match line {
                "/sessions" => {
                    rows.push(("New session".into(), "/new".into()));
                    rows.push(("Fork current branch".into(), "/fork ".into()));
                    for row in data["sessions"].as_array().into_iter().flatten() {
                        let name = row["name"].as_str().unwrap_or("");
                        if name != self.session {
                            rows.push((
                                format!(
                                    "{name} {} · {} · #{} · {}",
                                    row["title"].as_str().unwrap_or_default(),
                                    row["branch"],
                                    row["head"],
                                    row["last_ms"]
                                ),
                                format!("/session {name}"),
                            ));
                        }
                    }
                    self.open("Sessions · current project", rows);
                    return true;
                }
                "/skills" => {
                    rows.push(("Manage MCP servers".into(), "/mcp".into()));
                    rows.push(("Disable skills".into(), "/skills off".into()));
                    rows.push((
                        "Enable $name selection for non-manual skills".into(),
                        "/skills auto".into(),
                    ));
                    rows.push((
                        format!(
                            "Selected {} · automatic {}",
                            settings::display(&data["active"]),
                            settings::display(&data["auto"])
                        ),
                        String::new(),
                    ));
                    for reason in data["skipped"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                    {
                        rows.push((format!("Skipped · {reason}"), String::new()));
                    }
                    for item in data["skills"].as_array().into_iter().flatten() {
                        if let (Some(name), Some(src)) =
                            (item["name"].as_str(), item["source"].as_str())
                        {
                            rows.push((
                                format!(
                                    "{src}/{name}{} · {}",
                                    if item["manual"] == true {
                                        " [manual]"
                                    } else {
                                        ""
                                    },
                                    settings::display(&item["description"])
                                ),
                                format!("/skills {src}/{name}"),
                            ));
                        }
                    }
                    "Skills and MCP"
                }
                "/mcp" => {
                    rows.push((
                        format!(
                            "Project trust {} · loaded {} · last prompt delta {} tokens",
                            settings::display(&data["trusted_project"]),
                            data["loaded"].as_array().map_or(0, Vec::len),
                            settings::display(&self.context["mcp"]["delta"])
                        ),
                        String::new(),
                    ));
                    for error in data["errors"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                    {
                        rows.push((format!("Skipped · {error}"), String::new()));
                    }
                    if let Some(reason) = &self.last_mcp_error {
                        rows.push((format!("Last MCP error · {reason}"), String::new()));
                    }
                    if data["servers"].as_array().is_some_and(Vec::is_empty) {
                        rows.push(("No registered servers".into(), String::new()));
                    }
                    for item in data["servers"].as_array().into_iter().flatten() {
                        let name = item["name"].as_str().unwrap_or("");

                        let transport = if item["spec"]["url"].is_string() {
                            "loopback HTTP"
                        } else {
                            "isolated stdio"
                        };
                        let state = if item["connected"] == true {
                            "connected"
                        } else {
                            "disconnected"
                        };
                        rows.push((format!("{name} · {transport} · {state}"), String::new()));
                        if item["connected"] == true {
                            rows.push((
                                format!("List {name} · {} tools", item["tool_count"]),
                                format!("/mcp list {name}"),
                            ));
                            rows.push((format!("Stop {name}"), format!("/mcp stop {name}")));
                            rows.push((
                                format!("Reconnect {name}"),
                                format!("/mcp restart {name}"),
                            ));
                        } else {
                            rows.push((
                                format!("Inspect start for {name}"),
                                format!("/mcp inspect {name}"),
                            ));
                        }
                    }
                    self.open("MCP · explicit local connections", rows);
                    return true;
                }
                _ if line.starts_with("/mcp list ") => {
                    let server = data["server"].as_str().unwrap_or_default();
                    for name in data["tools"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                    {
                        let action = if data["loaded"]
                            .as_array()
                            .is_some_and(|tools| tools.iter().any(|v| v == name))
                        {
                            "unload"
                        } else {
                            "load"
                        };
                        rows.push((
                            format!("{action} {server}/{name}"),
                            format!("/mcp {action} {server} {name}"),
                        ));
                    }
                    "MCP schemas · select to load or unload"
                }
                "/context" => {
                    self.show_dashboard(dashboard::View::Context);
                    return true;
                }
                "/profile" => {
                    for v in data["profiles"].as_array().into_iter().flatten() {
                        if let Some(key) = v[0].as_str() {
                            let cap = self.config["seq_ctx"].as_u64().map(|n| n / 1024);
                            let requested = v[2].as_u64().unwrap_or_default();
                            let limited = if cap.is_some_and(|n| requested > n) {
                                " · capped in preview"
                            } else {
                                ""
                            };
                            rows.push((
                                format!(
                                    "{key} · {} · {}k · swarm {}{limited}",
                                    settings::display(&v[1]),
                                    requested,
                                    settings::display(&v[3])
                                ),
                                format!("/profile {key}"),
                            ));
                        }
                    }
                    "Profiles · select to preview"
                }
                "/engine capabilities" => "Session and worker capabilities",
                "/model" => "Model · startup selection",
                "/permissions" => "Tool permissions",
                "/context results" => {
                    for row in data["results"].as_array().into_iter().flatten() {
                        if let Some(key) = row["key"].as_str() {
                            rows.push((
                                format!(
                                    "Omit {} · {} bytes · reprocess {} later text bytes",
                                    row["name"], row["bytes"], row["later_text_bytes"]
                                ),
                                format!("/context omit {key}"),
                            ));
                        }
                    }
                    "Tool results · active context"
                }
                "/swarm" => {
                    self.show_dashboard(dashboard::View::Swarm);
                    return true;
                }
                "/status" => {
                    self.show_dashboard(dashboard::View::Status(data.clone()));
                    return true;
                }
                "/attachments" => {
                    for file in data["attachments"].as_array().into_iter().flatten() {
                        if let Some(id) = file["id"].as_str() {
                            rows.push((
                                format!("Detach {}", file["name"]),
                                format!("/detach {id}"),
                            ));
                        }
                    }
                    "Attachments"
                }
                "/help" => {
                    rows.extend(
                        self.prefs
                            .conflicts
                            .iter()
                            .map(|s| (s.clone(), String::new())),
                    );
                    "Help · Ctrl+5 requires an explicit key event"
                }
                _ => return false,
            }
        };
        let text = serde_json::to_string_pretty(data).unwrap_or_default();
        let lines = render::wrap(&text, self.w.saturating_sub(4).max(1));
        if data.get("confirm").is_some() {
            let confirm = rows.pop().unwrap();
            rows.extend(lines.into_iter().map(|s| (s, String::new())));
            rows.push(confirm);
        } else {
            rows.extend(lines.into_iter().map(|s| (s, String::new())));
        }
        self.open(title, rows);
        true
    }
    pub fn busy(&mut self, line: &str) -> bool {
        if !self.running {
            return false;
        }
        match line {
            "/context" => self.show_dashboard(dashboard::View::Context),
            "/swarm" => self.show_dashboard(dashboard::View::Swarm),
            _ if line == "/status"
                || history::status_question(line)
                || line
                    .strip_prefix("/btw ")
                    .is_some_and(history::status_question) =>
            {
                match Store::open(
                    Path::new(&self.path),
                    &self.session,
                    false,
                    session::Projection::Index,
                    None,
                    &mut |_| {},
                ) {
                    Ok((db, s)) => self.show_dashboard(dashboard::View::Status(db.status(&s))),
                    Err(e) => self.log.add(Role::Error, &e.to_string()),
                }
            }
            _ => return false,
        }
        true
    }

    pub fn editor(&mut self) -> Result<()> {
        ensure!(!self.running, "editor requires idle chat");
        let editor = std::env::var("VISUAL")
            .or_else(|_| std::env::var("EDITOR"))
            .unwrap_or_else(|_| "/usr/bin/nano".into());
        let editor = editor_path(&editor)?;
        let file = self
            .private
            .join(format!("draft-{}-{}.txt", std::process::id(), stamp()));
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)?;
        let result = (|| -> Result<()> {
            f.write_all(self.draft.as_bytes())?;
            drop(Terminal);
            let result = std::process::Command::new(editor).arg(&file).status();
            std::mem::forget(Terminal::enter()?);
            ensure!(result?.success(), "editor failed, draft retained");
            let f = fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(&file)?;
            ensure!(
                f.metadata()?.is_file() && f.metadata()?.len() <= 1 << 20,
                "invalid editor result"
            );
            let mut s = String::new();
            std::io::Read::read_to_string(&mut &f, &mut s)?;
            self.save();
            self.replace(clean(&s));
            Ok(())
        })();
        let _ = fs::remove_file(file);
        result
    }
}

fn editor_path(editor: &str) -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    if Path::new(editor).is_absolute() {
        return Ok(editor.into());
    }
    ensure!(
        !editor.contains('/') && !editor.is_empty(),
        "set EDITOR to an executable name or absolute path without arguments"
    );
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(editor))
        .find(|path| {
            path.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .context("editor not found on PATH, set EDITOR to an executable without arguments")
}
