//! Opt-in coding harness. All backends share one tool loop.
#[cfg(not(test))]
#[macro_use(eprintln)]
extern crate stdio;

use anyhow::{Context, Result, bail, ensure};
use backend::Backend;
use output::say;
use runtime::{Job, Options};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use session::Store;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod backend;
mod budget;
mod chat;
mod chat_actions;
mod check;
mod context;
mod control;
mod controls;
mod events;
mod excerpt;
mod experiments;
mod extend;
mod handoff;
mod history;
pub mod inference;
mod intent;
mod invocation;
mod launcher;
mod live;
mod mcp;
mod media;
mod output;
mod replay;
mod route;
mod runtime;
mod session;
mod signals;
mod skills;
pub mod storage;
mod swarm;
mod tools;
mod ui;
mod wire;
mod workspace;
use routing::sha as hash;
fn stamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn tail(s: &str, n: usize) -> &str {
    &s[s.ceil_char_boundary(s.len().saturating_sub(n))..]
}
const HELP: &str = include_str!("help.txt");

/// Only the bare interactive executable owns a companion server.
pub fn interactive() -> Result<()> {
    run(&["chat".into(), "--tui".into()], true)
}

pub fn main(args: &[String]) -> Result<()> {
    run(args, false)
}

fn run(args: &[String], start_engine: bool) -> Result<()> {
    if args.is_empty() || matches!(args[0].as_str(), "--help" | "-h") {
        return say(HELP);
    }
    if args[0] == "models" && args.get(1).is_some_and(|op| op == "list") {
        ensure!(
            args[2..]
                .iter()
                .all(|arg| matches!(arg.as_str(), "--offline" | "--json")),
            "models list [--offline] [--json]"
        );
        return say(backend::profiles());
    }
    let mut worker = None;
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(cli(args, &mut worker, start_engine));
    if let Some(thread) = worker {
        thread
            .join()
            .map_err(|_| anyhow::anyhow!("engine worker failed"))?;
    }
    signals::pass_on();
    result
}
async fn cli(
    args: &[String],
    _worker: &mut Option<std::thread::JoinHandle<()>>,
    start_engine: bool,
) -> Result<()> {
    let invocation::Invocation {
        root,
        mut opts,
        setup,
        offline,
        direct,
        target,
        action,
    } = invocation::parse(args)?;
    if direct {
        intent::widen();
    }
    let fast = controls::fast(action.command, &action.task, &opts);
    let root = Path::new(root).canonicalize()?;
    let status_only = action.status_only(&opts);
    if offline {
        controls::offline(
            &root,
            status_only && fast && action.command != "correct",
            &opts,
        )?;
    }
    if action.command == "migrate" {
        ensure!(action.task.is_empty(), "migrate [--dry-run | --apply]");
        let data = session::portable::migrate(&root, action.session, action.collect)?;
        return say(json!({"schema":1,"session":action.session,"data":data}));
    }
    opts.policy.route = route::Shared::open(&setup, &opts.policy)?;
    if action.command == "catalog" {
        return route::catalog(&root, action.session, &action.task, &opts);
    }
    let mut notes = vec![];
    // Take the session lease before allocating the model.
    let session_store = action.open(&root, &opts, status_only, &mut notes)?;
    let _server = if start_engine {
        ensure!(
            action.screen.enabled(action.json_mode),
            "crimson needs an interactive terminal"
        );
        launcher::connect(target.port).await?
    } else {
        None
    };
    let kind = target.kind;
    let default_http = (kind == "http").then_some((target.port, target.adapter));
    let mut backend = target.connect(
        fast,
        opts.experiments.checkpoint,
        session_store.as_ref(),
        _worker,
    )?;
    backend.restrict_tools(action.no_tools);
    backend.set_rendering(action.render);
    if action.command == "doctor" {
        return controls::doctor(
            kind,
            &mut backend,
            &opts,
            action.probe_json,
            action.calibrate,
            args[0] == "models",
        )
        .await;
    }
    let (mut db, mut s) = session_store.context("missing session")?;
    if opts.policy.remote {
        ensure!(
            s.tree.is_empty() && s.turn == 0 && opts.policy.check.is_none(),
            "need fresh empty task store"
        );
    }
    for path in &opts.attachments {
        ensure!(!opts.policy.remote, "task isolation");
        media::attach(&mut db, &mut s, path).await?;
    }
    let invocation::Action {
        command,

        screen,
        json_mode,
        ..
    } = &action;
    let interactive = screen.enabled(*json_mode);
    let draft = opts.experiments.draft_prefill && backend.is_native();
    let read = draft || (screen.events && live::enabled());
    let lines = experiments::Lines::new(!interactive && *command == "chat" && read)?;
    let chat = chat::Chat {
        db,
        s,
        backend,
        default_http,
        initial: opts.clone(),
        opts,
        root,
        lines,
        draft: None,
        engine: Default::default(),
        mcp: Default::default(),
        skills: Default::default(),
    };
    if interactive {
        return ui::run(chat, action.screen, action.session, &notes).await;
    }
    dispatch(chat, action, status_only).await
}

async fn dispatch(
    mut chat: chat::Chat,
    action: invocation::Action<'_>,
    status_only: bool,
) -> Result<()> {
    let invocation::Action {
        command,
        task,
        keep,
        collect,
        screen,
        json_mode,
        ..
    } = action;
    let mut seq = 0;
    while !signals::ended() {
        let line = if command == "chat" {
            let Some(line) = chat.lines.next().await? else {
                break;
            };
            line
        } else {
            format!("/{command} {task}")
        };
        if line == "/quit" {
            break;
        }
        if line.is_empty() {
            continue;
        }
        if screen.events {
            events::step(&mut chat, &line, &mut seq).await?;
            continue;
        }
        let outcome = chat.execute(command, &line, keep, collect).await;
        if let Err(e) = &outcome
            && !chat.opts.policy.remote
            && let Some(hint) = output::owners(e)
        {
            eprintln!("{hint}");
        }
        let data = match outcome {
            Ok(data) => data,
            Err(e) if command == "chat" => {
                // What the store holds is what a restart would continue from.
                chat.recover()?;
                if json_mode {
                    say(
                        json!({"schema":1,"session":chat.db.session_name(),"branch":chat.db.branch,"commit":chat.db.head,"error":format!("{e:#}")}),
                    )?;
                } else {
                    eprintln!("crimson: {e:#}");
                }
                continue;
            }
            Err(e) => return Err(session::schema::explain(e, chat.db.directory())),
        };
        if chat.opts.diagnostics {
            controls::report(status_only || line == "/status", &data);
        }
        let row = json!({"schema":1,"session":chat.db.session_name(),"branch":chat.db.branch,"commit":chat.db.head,"data":data});
        if json_mode {
            say(row)?
        } else {
            output::human(command, &data)?;
        }
        if command != "chat" {
            break;
        }
    }
    Ok(())
}
