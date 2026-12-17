use super::*;
use chat::Chat;
impl Chat {
    pub async fn action(&mut self, cmd: &str, arg: &str, line: &str) -> Result<Option<Value>> {
        if cmd == "/skills" {
            return Ok(Some(self.skills.command(
                &self.root,
                self.opts.policy.trust,
                arg,
            )?));
        }
        if cmd == "/mcp" {
            let out = self
                .mcp
                .command(arg, &self.root, &self.db.obj, &mut self.opts.policy)
                .await;
            // A failed start may still have dropped the old connection.
            self.offer_tools().await?;
            return Ok(Some(out?));
        }
        let opt = &self.opts;
        let s = &mut self.s;
        let db = &mut self.db;
        Ok(Some(match cmd {
            "/live-plan" => live::latest(db, arg)?,
            "/help" => json!({"help":HELP.lines().collect::<Vec<_>>()}),
            "/context" if arg == "results" => {
                // Raw text size is available offline. It excludes template
                // overhead, attachments and tool arguments, so don't imply
                // a token count or a measured cache hit.
                let mut later = 0;
                let mut results = Vec::new();
                for (i, m) in s.messages.iter().enumerate().rev() {
                    let bytes = m["content"].as_str().unwrap_or_default().len();
                    if m["role"] == "tool" {
                        results.push(json!({"name":m["name"],"bytes":bytes,
                            "key":format!("{}@{i}",db.head),"later_text_bytes":later}));
                    }
                    later += bytes;
                }
                results.reverse();
                json!({"results":results,"cost":"Omitting a result requires prefilling the messages after it again."})
            }
            "/context" if arg.starts_with("omit ") => {
                let (head, index) = arg[5..].split_once('@').context("use /context results")?;
                ensure!(
                    head.parse::<i64>()? == db.head,
                    "stale selection, inspect again"
                );
                s.validate_commit()?;
                let mut next = s.clone();
                let row = next
                    .messages
                    .get_mut(index.parse::<usize>()?)
                    .context("no result")?;
                ensure!(row["role"] == "tool", "only tool output can be omitted");
                row["content"] =
                    json!(json!({"omitted":true,"note":"Output omitted by user."}).to_string());
                // Positions and archive links are unchanged. Prompt sizes are stale.
                next.context = json!({"last":s.context["last"],"origins":s.context["origins"]});
                let old = db.head;
                db.save(
                    &next,
                    "omit_result",
                    json!({"source":old,"index":index}),
                    true,
                )?;
                *s = next;
                json!({"omitted":index,"restore":format!("/restore {old}"),
                    "cost":"The next request must prefill from the omitted result onward."})
            }
            "/rename" => {
                let title = arg.trim();
                ensure!(
                    !title.is_empty()
                        && title.len() <= 128
                        && ui::clean(title) == title
                        && !title.contains(['\n', '\t']),
                    "expected short title"
                );
                db.save(s, "rename", json!({"title":title}), true)?;
                json!({"title":title,"session":db.session_name()})
            }
            "/sessions" => db.sessions(arg)?,
            "/new" | "/session" => {
                ensure!(
                    !opt.experiments.checkpoint,
                    "restart with --session for session-bound checkpoints"
                );
                let name = if arg.is_empty() && cmd == "/new" {
                    format!("chat-{}", stamp())
                } else {
                    arg.to_string()
                };
                let mut notes = vec![];
                let (store, state) =
                    db.open_session(&name, cmd == "/new", &mut |n| notes.push(n.to_owned()))?;
                let disabled = self.backend.no_tools();
                let render = self.backend.rendering();
                if let Some((_, selected)) = store.selection()? {
                    ensure!(
                        self.default_http.is_some(),
                        "open this bound session with --session and HTTP"
                    );
                    self.backend = selected.reconnect(disabled)?;
                    self.engine.config = Value::Null;
                } else if let Some((port, adapter)) = self.default_http {
                    self.backend = Backend::http_adapter(port, adapter);
                    self.backend.restrict_tools(disabled);
                    self.engine.config = Value::Null;
                } else {
                    ensure!(
                        !self.backend.is_http(),
                        "restart with --session after leaving the private worker"
                    );
                }
                self.backend.set_rendering(render);
                *db = store;
                *s = state;
                self.engine.reset_session();
                self.opts = self.initial.clone();
                self.skills = Default::default();
                self.mcp = Default::default();
                self.opts.policy.route.leave()?;
                json!({"session":name,"branch":db.branch,"head":db.head,"status":db.status(s),"notes":notes})
            }
            "/undo" => {
                ensure!(opt.policy.edit, "requires isolated-edit");
                db.undo_edit(s, arg)?
            }
            "/snapshot" => {
                db.save(s, "bookmark", Value::Null, true)?;
                json!({"saved":db.head,"restore":format!("/restore {}",db.head)})
            }
            "/clear" => {
                let old = db.head;
                s.messages.clear();
                s.book = s.book.compacted(0);
                s.attachments.clear();
                s.task.clear();
                s.context = Value::Null;
                db.save(s, "clear", json!({"source":old}), true)?;
                json!({"active_context":"cleared","kept":"files, pins, evidence and prior history","source":old,
                    "stored_in":db.directory(),"stored_bytes":db.stored_bytes(),
                    "note":"Nothing was deleted. The text of earlier turns stays there unencrypted until you delete that directory"})
            }
            "/detach" => {
                let id = s
                    .attachments
                    .iter()
                    .position(|v| v["id"] == arg)
                    .context("use /detach ID")?;
                s.attachments.remove(id);
                db.save(s, "detach", json!({"id":arg}), true)?;
                json!({"detached":arg})
            }
            "/attachments" => {
                json!({"attachments":s.attachments,"ocr":false,"remove":"/detach ID"})
            }
            "/permissions" => {
                let apply = if opt.policy.new_project {
                    "automatic for this new project after completed turns"
                } else {
                    "separate explicit CLI command"
                };
                json!({"isolated_edit":opt.policy.edit,"check":opt.policy.check,"apply":apply,
                    "network":"no model network tools","workspace":"filtered immutable snapshot"})
            }
            "/swarm" if arg.is_empty() => {
                json!({"roles":["P contract","A implementation","B independent tests","C review"],"slots":self.engine.config["seqs"],"required":"isolated-edit and --check","enabled":opt.settings.swarm,"use":"/swarm TASK or /swarm2 TASK"})
            }
            "/plan" | "/review" => {
                let mut read = opt.clone();
                read.policy.loaded.clear();
                read.policy.edit = false;
                read.policy.check = None;
                let scope = if cmd == "/plan" {
                    "Plan the work without edits."
                } else {
                    "Review the isolated git_diff. Give findings with file locations and state what remains unverified."
                };
                let mut row = Job {
                    db,
                    s,
                    opt: &read,
                    backend: &mut self.backend,
                }
                .run(&format!("{scope} {arg}"), true)
                .await?;
                row["reviewed_snapshot"] = json!(workspace::fingerprint(&s.tree));
                row["evidence"] = db.status(s);
                row
            }
            _ if line.trim().to_lowercase().trim_end_matches('.')
                == "nutze für diesen fix den swarm und lass ihn unabhängig prüfen" =>
            {
                ensure!(!s.task.is_empty(), "no task yet, use /swarm TASK");
                let task = s.task.clone();
                Job {
                    db,
                    s,
                    opt,
                    backend: &mut self.backend,
                }
                .reviewed_task(&self.root, &task, false)
                .await?
            }
            _ if opt.settings.swarm
                && !chat::command_line(line)
                && history::direct(line).is_none() =>
            {
                Job {
                    db,
                    s,
                    opt,
                    backend: &mut self.backend,
                }
                .reviewed_task(&self.root, line, false)
                .await?
            }
            _ => return Ok(None),
        }))
    }
}
