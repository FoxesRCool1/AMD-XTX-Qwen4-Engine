//! Format 7. A portable event references the immutable, content-addressed projection
//! of the same sequence. Never copy free text, model requests or tool arguments into
//! this index. The local object store and the original event rows travel with it.
use super::*;
use rusqlite::Row;
mod audit;
mod plans;
pub(crate) use plans::{record_plan, verify_plan};

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Content {
    Text {
        message: usize,
    },
    Attachment {
        object: String,
    },
    ToolRequest {
        call: String,
    },
    ToolResult {
        call: String,
    },
    Evidence {
        count: usize,
    },
    PinChange {
        revision: u64,
        active: usize,
    },
    Approval {
        transferable: bool,
    },
    Memory {
        source: i64,
        archive: String,
        excerpts: usize,
    },
    ModelChange {
        binding: String,
    },
    Exchange {
        assistant: usize,
        results: usize,
    },
    Projection,
}

struct Event {
    id: i64,
    parent: i64,
    branch: String,
    kind: String,
    data: String,
    state: String,
    stable: bool,
    created: i64,
}

const SELECT: &str = "select seq,parent,branch,kind,data,state,stable,created from events";

impl Event {
    fn read(r: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get(0)?,
            parent: r.get(1)?,
            branch: r.get(2)?,
            kind: r.get(3)?,
            data: r.get(4)?,
            state: r.get(5)?,
            stable: r.get(6)?,
            created: r.get(7)?,
        })
    }

    fn digest(&self, body: &str) -> Result<String> {
        Ok(hash(serde_json::to_vec(&(
            self.id,
            self.parent,
            &self.branch,
            &self.kind,
            &self.data,
            &self.state,
            self.stable,
            self.created,
            body,
        ))?))
    }

    fn body(&self, s: Option<&State>, data: &Value) -> Result<String> {
        let (role, author, trust, visibility) = match self.kind.as_str() {
            "user" if self.branch.starts_with("role-") => ("user", "harness", "record", "local"),
            "user" | "steer" | "live_pin" | "/pin" | "/pin-id" | "/unpin" | "/unpin-id"
            | "correction" | "attach" | "detach" | "apply_start" => {
                ("user", "user", "instruction", "visible")
            }
            "turn" | "round" | "tool_start" => ("assistant", "model", "untrusted", "visible"),
            "tool_end" | "tool_gate" | "tool_reuse" | "check_end" => {
                ("tool", "tool", "untrusted", "visible")
            }
            _ => ("system", "harness", "record", "local"),
        };
        let mut content = vec![];
        if let Some(s) = s {
            let object = |key: &str| -> Result<String> {
                let digest = data[key].as_str().context("missing object reference")?;
                ensure!(
                    digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()),
                    "invalid object reference"
                );
                Ok(digest.into())
            };
            let call = || effect_id(data).map(hash);
            match self.kind.as_str() {
                "round" => {
                    if let Some(assistant) =
                        s.messages.iter().rposition(|m| m["role"] == "assistant")
                    {
                        content.push(Content::Exchange {
                            assistant,
                            results: s.messages.len() - assistant - 1,
                        });
                    }
                }
                "user" | "steer" | "turn"
                    if s.messages.last().is_some_and(|m| m["role"] == role) =>
                {
                    content.push(Content::Text {
                        message: s.messages.len() - 1,
                    })
                }
                "attach" | "detach" => content.push(Content::Attachment {
                    object: object("id")?,
                }),
                "tool_start" => content.push(Content::ToolRequest { call: call()? }),
                "tool_end" | "tool_cancelled" | "tool_reuse" | "tool_gate" => {
                    content.push(Content::ToolResult { call: call()? })
                }
                "check_end" => content.push(Content::Evidence {
                    count: s.tests.len(),
                }),
                "/pin" | "/pin-id" | "/unpin" | "/unpin-id" | "live_pin" | "correction"
                | "merge" => content.push(Content::PinChange {
                    revision: s.book.revision,
                    active: s.pins.len(),
                }),
                "apply_start" | "approval" => content.push(Content::Approval {
                    transferable: false,
                }),
                "compact" => content.push(Content::Memory {
                    source: data["source"]
                        .as_i64()
                        .context("missing archive revision")?,
                    archive: object("archive")?,
                    excerpts: s.context["origins"].as_array().map_or(0, Vec::len),
                }),
                _ => {}
            }
            if self.kind == "tool_end" && data["output"]["run"].is_string() {
                content.push(Content::Evidence {
                    count: s.tests.len(),
                });
            }
            if matches!(self.kind.as_str(), "request" | "model_switch")
                && let Some(binding) = data["binding"].as_str()
            {
                content.push(Content::ModelChange {
                    binding: hash(binding),
                });
            }
        }
        if content.is_empty() {
            content.push(Content::Projection);
        }
        ensure!(
            self.state.len() == 64 && self.state.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid state reference"
        );
        Ok(
            json!({"version":1,"id":self.id,"parent":self.parent,"branch":hash(&self.branch),
            "role":role,"author":author,"trust":trust,"visibility":visibility,
            "job":data["job"].as_i64(),"plan_revision":data["plan_revision"].as_u64(),
            "state":self.state,"content":content})
            .to_string(),
        )
    }

    fn write(&self, db: &Connection, s: Option<&State>, data: &Value) -> Result<()> {
        let body = self.body(s, data)?;
        db.prepare_cached("insert into journal values(?,?,?)")?
            .execute(params![self.id, body, self.digest(&body)?])?;
        Ok(())
    }

    fn check(&self, db: &Connection) -> Result<String> {
        let (body, digest): (String, String) = db
            .prepare_cached("select body,digest from journal where seq=?")?
            .query_row([self.id], |r| Ok((r.get(0)?, r.get(1)?)))
            .context("missing journal event")?;
        ensure!(
            self.digest(&body)? == digest,
            "journal checksum mismatch at event {}",
            self.id
        );
        Ok(body)
    }
}

// New rows keep the request-local provider ID in id for old readers.
// Older journals have no internal call_id.
fn effect_id(data: &Value) -> Result<&str> {
    data.get("call_id")
        .unwrap_or(&data["id"])
        .as_str()
        .context("missing effect id")
}

fn event(db: &Connection, id: i64) -> Result<Event> {
    Ok(db
        .prepare_cached(&format!("{SELECT} where seq=?"))?
        .query_row([id], Event::read)?)
}

pub(super) fn append(db: &Connection, id: i64, s: &State, data: &Value) -> Result<()> {
    event(db, id)?.write(db, Some(s), data)
}

pub(super) fn verify(db: &Connection, id: i64) -> Result<()> {
    if schema::version(db)? >= 7 {
        event(db, id)?.check(db)?;
    }
    Ok(())
}

pub(super) fn verify_plans(db: &Connection) -> Result<()> {
    plans::scan(db, schema::version(db)?, false)?;
    Ok(())
}

pub(super) fn create(db: &Connection, obj: &Objects, version: i64) -> Result<()> {
    db.execute_batch("create table journal(seq integer primary key, body text not null,digest text not null);
        create table journal_plans(job integer, revision integer, body text not null,digest text not null, primary key(job,revision));")?;
    if version > 0 {
        audit::scan(db, obj, version, true)?;
    }
    Ok(())
}

/// Standalone command. No workspace capture, worker, project tools or new session.
pub(crate) fn migrate(root: &Path, session: &str, apply: bool) -> Result<Value> {
    let path = place(root, session)?;
    let obj = opening::prepare(&path, root, session, false, true, &mut |_| {})?;
    let (_writer, _reader) = opening::lease(&path, &obj, apply, true, None)?;
    let file = path.join("history.sqlite");
    let (version, mut result) = schema::look(&file, |db| {
        let tx = db.unchecked_transaction()?;
        let version = schema::version(&tx)?;
        ensure!(version > 0, "empty session");
        Ok((version, audit::scan(&tx, &obj, version, false)?))
    })
    .map_err(|e| schema::explain(e, &path))?;
    let changed = apply && version < schema::FORMAT;
    if changed {
        schema::open(&path, true, &mut |note| eprintln!("agent: {note}"))
            .map_err(|e| schema::explain(e, &path))?;
    }
    result["from"] = json!(version);
    result["target"] = json!(schema::FORMAT);
    result["changed"] = json!(changed);
    result["dry_run"] = json!(!apply);
    Ok(result)
}

pub(super) fn canonicalize(root: &mut Value) -> Result<()> {
    let tokens = |v: &Value| {
        ["token_ids", "tokens", "input_ids"]
            .iter()
            .any(|key| v[*key].is_array())
            || v.as_array()
                .is_some_and(|a| !a.is_empty() && a.iter().all(Value::is_u64))
    };
    let lost = "not reconstructible: token IDs without source text and matching tokenizer";
    ensure!(
        !tokens(root) || root["messages"].as_array().is_some_and(|a| !a.is_empty()),
        "{lost}"
    );
    ensure!(!tokens(&root["messages"]), "{lost}");
    for (i, msg) in root
        .get_mut("messages")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .enumerate()
    {
        ensure!(
            !(tokens(msg) && !msg["content"].is_string() || tokens(&msg["content"])),
            "message {i} {lost}"
        );
        // A legacy client could include its tokenizer cache or private transport
        // fields next to the text. Reconstruct only fields used by the dialog.
        if let Some(fields) = msg.as_object_mut() {
            fields.retain(|k, _| {
                matches!(
                    k.as_str(),
                    "role" | "content" | "tool_calls" | "tool_call_id" | "name"
                )
            });
        }
    }
    Ok(())
}
