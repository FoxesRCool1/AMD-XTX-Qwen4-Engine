//! Executes the calls routing owns. Every path has been through `gate` before.
use super::*;

enum Step {
    Done(Value),
    Native(String, Value),
    Canned(String),
    Mcp(String, Value),
}

pub async fn run(
    c: &Call,
    a: &Value,
    db: &mut Store,
    s: &mut State,
    backend: &mut Backend,
    opt: &Options,
) -> Result<Value> {
    let scope = format!("{}/{}", db.id, db.branch);
    let (step, limit, event) = {
        let mut r = opt.policy.route.lock().context("routing is off")?;
        let mut event = None;
        let snap = r.registry.snapshot();
        let (e, args) = r.target(&snap, &scope, c, a)?;
        let step = match e.name.as_str() {
            native::SEARCH if e.native() => {
                r.hand_out(s);
                let (out, row) = r.find(&scope, &args)?;
                event = Some(row);
                Step::Done(out)
            }
            "request_user_input" if e.native() => {
                r.question = args["question"].as_str().map(str::to_owned);
                Step::Done(json!({"asked":true}))
            }
            "engine_restore" if e.native() => Step::Native(
                "engine_configure".into(),
                json!({"fields":r.previous.clone().context("no earlier settings in this session")?}),
            ),
            name if e.native() => Step::Native(name.into(), args),
            name => match r.servers.iter().find(|v| v.name == e.namespace) {
                Some(server) => Step::Canned(server.answer(name, &args)),
                None => Step::Mcp(e.alias(), args),
            },
        };
        (step, e.output_bytes.unwrap_or(4096) as usize, event)
    };
    if let Some(event) = event {
        db.save(s, "tool_search", event, false)?;
    }
    match step {
        Step::Done(out) => Ok(out),
        Step::Canned(text) => {
            let mut out = json!({"text":&text[..text.floor_char_boundary(limit)]});
            if text.len() > limit {
                // A cut result says so and stays available in full by its hash.
                out["truncated"] = json!(true);
                out["bytes"] = json!(text.len());
                out["artifact"] = json!(db.obj.put(&text)?);
            }
            Ok(out)
        }
        Step::Mcp(alias, args) => {
            let tool = opt.policy.loaded.iter().find(|t| t.qualified() == alias);
            let Some(tool) = tool else {
                let mut part = alias.splitn(3, "__").skip(1);
                let (server, name) = (
                    part.next().unwrap_or_default(),
                    part.next().unwrap_or_default(),
                );
                bail!(
                    "The user must approve this call first: /mcp load {server} {name}, then /mcp allow {server} {name} {args}"
                );
            };
            tool.invoke(&db.obj, &args).await
        }
        Step::Native(name, args) => {
            let call = s.pending.clone().context("missing tool intent")?;
            native(&name, &args, &call, db, s, backend, opt).await
        }
    }
}

async fn native(
    name: &str,
    a: &Value,
    call: &str,
    db: &mut Store,
    s: &mut State,
    backend: &mut Backend,
    opt: &Options,
) -> Result<Value> {
    Ok(match name {
        "task_status" => {
            let status = db.status_during(s, Some(call));
            let files: Vec<_> = s
                .tree
                .iter()
                .filter(|(p, v)| s.base.get(*p) != Some(*v))
                .map(|(p, _)| p)
                .take(50)
                .collect();
            json!({"task":tail(&s.task, 400),"turn":s.turn,"changed_files":files,
                "check":status["result"],"check_is_current":status["current"],
                "instructions":s.pins.len()})
        }
        "get_test_evidence" => evidence(db, s, call),
        "read_symbol" => {
            s.counters.searches += 1;
            symbol::read(&db.obj, s, a)?
        }
        "engine_status" | "engine_models" => {
            let control = &opt.policy.control;
            control.call(name, a, backend, db, s, opt).await?
        }
        "engine_configure" => {
            let fields = match a["fields"].as_str() {
                Some(text) => text.to_owned(),
                None => fields(a)?,
            };
            let control = &opt.policy.control;
            let plan = control
                .call(
                    "engine_plan",
                    &json!({"settings":fields}),
                    backend,
                    db,
                    s,
                    opt,
                )
                .await?;
            let id = json!({"id":plan["preview"]["id"]});
            control
                .call("engine_apply", &id, backend, db, s, opt)
                .await?;
            let p = &plan["preview"];
            json!({"proposed":p["after"],"before":p["before"],"context_to_compact":p["reduction"],
                "applied":false,"note":"The user has to confirm. Nothing has changed yet."})
        }
        _ => bail!("unknown tool"),
    })
}

/// One change, checked as a whole by the same plan the user's own commands use.
fn fields(a: &Value) -> Result<String> {
    let mut list = vec![];
    for (key, name, unit) in [
        ("effort", "effort", ""),
        ("context_ki", "context", "k"),
        ("output_tokens", "output", ""),
        ("thinking_tokens", "thinking", ""),
        ("temperature", "temperature", ""),
    ] {
        match &a[key] {
            Value::Null => {}
            Value::String(v) => list.push(format!("{name}={v}{unit}")),
            v => list.push(format!("{name}={v}{unit}")),
        }
    }
    ensure!(!list.is_empty(), "no setting given");
    Ok(list.join(" "))
}

/// Never a bare yes: what ran, on which state, and why it may no longer count.
fn evidence(db: &Store, s: &State, call: &str) -> Value {
    let status = db.status_during(s, Some(call));
    let last = &status["check"];
    if last.is_null() {
        return json!({"result":"unverified","current":false,"reason":"no check has run in this session"});
    }
    let current = status["current"] == true;
    let reason = if current {
        Value::Null
    } else if last["snapshot"] != status["snapshot"] {
        json!("files changed after this check")
    } else if last["branch"] != json!(db.branch) {
        json!("this check belongs to another branch")
    } else if last["valid"] != true {
        json!("the check itself did not run properly")
    } else {
        json!("the workspace or Git HEAD changed, or the saved output is gone")
    };
    json!({"result":status["result"],"current":current,"reason":reason,
        "scope":last["scope"],"command":last["command"],"exit":last["exit"],"passed":last["passed"],
        "finished_unix_ms":last["finished"],"tested_snapshot":last["snapshot"],
        "current_snapshot":status["snapshot"],"tested_git_head":last["git_head"],
        "current_git_head":db.git_head(),"uncommitted_changes":status["changed"]})
}
