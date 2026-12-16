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
                let results=s.messages.iter().enumerate().filter(|(_,m)|m["role"]=="tool")
                .map(|(i,m)|json!({"name":m["name"],"bytes":m["content"].as_str().unwrap_or_default().len(),"key":format!("{}@{i}",db.head)})).collect::<Vec<_>>();
                json!({"results":results})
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
                json!({"omitted":index,"restore":format!("/restore {old}"),"cost":"retokenize on next request"})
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
                let (store, state) = db.open_session(&name, cmd == "/new")?;
                *db = store;
                *s = state;
                // Session options reset, but the backend is still the same.
                self.engine.reset_session();
                self.opts = self.initial.clone();
                self.skills = Default::default();
                self.mcp = Default::default();
                self.opts.policy.route.leave()?;
                json!({"session":name,"branch":db.branch,"head":db.head,"status":db.status(s)})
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
                s.attachments.clear();
                s.task.clear();
                s.context = Value::Null;
                db.save(s, "clear", json!({"source":old}), true)?;
                json!({"active_context":"cleared","kept":"files, pins, evidence and prior history","source":old})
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
                json!({"isolated_edit":opt.policy.edit,"check":opt.policy.check,"apply":"separate explicit CLI command","network":"no model network tools","workspace":"filtered immutable snapshot"})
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
