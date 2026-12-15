//! Opt-in coding harness. All backends share one tool loop.
use anyhow::{Context, Result, bail, ensure};
use backend::Backend;
use runtime::{Job, Options};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use session::Store;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod backend;
mod chat;
mod chat_actions;
mod check;
mod context;
mod control;
mod controls;
mod events;
mod experiments;
mod history;
mod mcp;
mod media;
mod replay;
mod runtime;
mod session;
mod skills;
pub mod storage;
mod swarm;
mod tools;
mod ui;
mod wire;
mod workspace;
fn hash(data: impl AsRef<[u8]>) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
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

pub fn main(args: &[String]) -> Result<()> {
    if args.is_empty() || matches!(args[0].as_str(), "--help" | "-h") {
        println!("{HELP}");
        return Ok(());
    }
    let mut worker = None;
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(cli(args, &mut worker));
    if let Some(thread) = worker {
        thread
            .join()
            .map_err(|_| anyhow::anyhow!("engine worker failed"))?;
    }
    result
}
async fn cli(args: &[String], _worker: &mut Option<std::thread::JoinHandle<()>>) -> Result<()> {
    let command = args[0].as_str();
    let mut args = args[1..].iter();
    let (mut root, mut session, mut kind, mut port) = (".", "default", "http", 8090u16);
    let mut opts = Options {
        policy: Default::default(),
        rounds: 32,
        tokens: 32768,
        seconds: 900,
        per_call: 8192,
        stream: true,
        effort: None,
        settings: Default::default(),
        seed: 11,
        stable_tool_results: false,
        close_turns: false,
        diagnostics: false,
        reference: false,
        experiments: Default::default(),
        attachments: vec![],
    };
    let mut keep = None;
    let mut collect = false;
    let mut native = Vec::<String>::new();
    let mut json_mode = false;
    let mut screen = ui::Flags::default();
    let mut offline = false;
    let mut replay = None;
    let mut task = vec![];
    while let Some(a) = args.next() {
        let mut val = || {
            args.next()
                .map(String::as_str)
                .context("missing option value")
        };
        match a.as_str() {
            "--workspace" => root = val()?,
            "--keep" if command == "gc" && keep.is_none() => {
                keep = Some(val()?.parse::<std::num::NonZeroUsize>()?.get())
            }
            "--apply" if command == "gc" => collect = true,
            "--feature" if matches!(command, "swarm" | "swarm2") => task.insert(0, a),
            "--session" => session = val()?,
            "--ctx"
            | "--kv"
            | "--host-expert-layers"
            | "--mmproj"
            | "--host-cache-budget"
            | "--seqs"
            | "--model"
            | "--ngram"
            | "--device"
            | "--park"
            | "--park-budget" => native.extend([a.clone(), val()?.into()]),
            "--hash-weights" => native.push(a.clone()),
            "--backend" => kind = val()?,
            "--attach" => opts.attachments.push(val()?.into()),
            "--port" => port = val()?.parse()?,
            "--replay" => {
                kind = "replay";
                replay = Some(val()?);
            }
            "--mode" => {
                opts.policy.edit = match val()? {
                    "read-only" => false,
                    "isolated-edit" => true,
                    _ => bail!("unknown mode"),
                }
            }
            "--check" => {
                let c = val()?;
                check::argv(c)?;
                opts.policy.check = Some(c.into())
            }
            "--seed" => opts.seed = val()?.parse()?,
            "--effort" => {
                let e = val()?;
                control::effort(e)?;
                opts.effort = Some(e.into());
            }
            "--task-pipe" => {
                ensure!(command == "run", "requires run");
                opts.policy.remote = true;
                json_mode = true;
            }
            "--checkpoint" => opts.experiments.checkpoint = true,
            "--tool-overlap" => opts.experiments.overlap = true,
            "--edit-handles" => opts.policy.edit_handles = true,
            "--repo-tools" => opts.policy.repo_tools = true,
            "--close-turns" => opts.close_turns = true,
            "--stable-tool-results" => opts.stable_tool_results = true,
            "--draft-context" => opts.experiments.draft_context = true,
            "--draft-prefill" => opts.experiments.draft_prefill = true,
            #[cfg(feature = "blink")]
            "--shadow" => opts.experiments.set_shadow(Path::new(val()?)),
            "--trust-project" if command == "chat" => opts.policy.trust = true,
            "--control-tools" if command == "chat" => opts.policy.control_tools = true,
            "--offline" => offline = true,
            "--diagnostics" => opts.diagnostics = true,
            "--spec" => native.extend([a.clone(), val()?.into()]),
            "--tui" if command == "chat" => screen.tui = true,
            "--plain" if command == "chat" => screen.plain = true,
            "--ascii" => screen.ascii = true,
            "--events" if command == "chat" => {
                screen.events = true;
                json_mode = true;
            }
            "--json" => json_mode = true,
            "--non-stream" => opts.stream = false,
            "--reference" => opts.reference = true,
            "--seconds" => opts.seconds = val()?.parse()?,
            "--rounds" => opts.rounds = val()?.parse()?,
            "--tokens" => opts.tokens = val()?.parse()?,
            "--per-call" => opts.per_call = val()?.parse()?,
            "--" => {
                task.extend(args);
                break;
            }
            x if x.starts_with('-') => bail!("unknown option {x}"),
            _ => task.push(a),
        }
    }
    ensure!(
        opts.tokens > 0
            && opts.per_call > 0
            && opts.per_call <= 262144
            && (1..=86400).contains(&opts.seconds)
            && opts.rounds <= 1024,
        "invalid budget"
    );
    let task = task.into_iter().cloned().collect::<Vec<_>>().join(" ");
    ensure!(
        native.is_empty() || kind == "native",
        "pass engine options to the HTTP server"
    );
    ensure!(
        !opts.experiments.checkpoint
            || (kind == "native"
                && !opts.policy.remote
                && matches!(command, "run" | "chat" | "resume")),
        "--checkpoint needs local native run, chat or resume"
    );
    let fast = controls::fast(command, &task, &opts);
    ensure!(
        !opts.policy.remote || opts.attachments.is_empty(),
        "no task attachments"
    );
    ensure!(
        opts.attachments.is_empty() || matches!(command, "run" | "chat" | "resume"),
        "--attach needs run, chat or resume"
    );
    let root = Path::new(root).canonicalize()?;
    let status_only = matches!(command, "status" | "correct")
        || (command == "btw" && history::status_question(&task))
        || (command == "run"
            && !opts.reference
            && !opts.policy.remote
            && history::status_question(&task)
            && opts.attachments.is_empty());
    if offline {
        ensure!(
            status_only
                && fast
                && command != "correct"
                && !root.join(".git").exists()
                && opts.policy.check.is_none()
                && !opts.policy.remote
                && opts.attachments.is_empty(),
            "--offline agent permits only direct status in non-Git workspaces; run inference with amd-engine-server --offline"
        );
    }
    // A native client must take the session lease before allocating the model.
    let session_store = if command == "doctor" {
        None
    } else {
        Some(Store::open(
            &root,
            session,
            !status_only
                && !matches!(
                    command,
                    "status" | "cancel" | "diff" | "btw" | "tree" | "recall" | "context"
                ),
            session::Projection::for_command(command, &task, status_only, collect)?,
            (command == "btw" && !status_only).then(|| Duration::from_secs(opts.seconds)),
        )?)
    };
    let backend = match if fast { "http" } else { kind } {
        #[cfg(feature = "native")]
        "native" => {
            let snapshot = if opts.experiments.checkpoint {
                let (db, _) = session_store.as_ref().context("missing session")?;
                Some(db.checkpoint()?)
            } else {
                None
            };
            let (_, router, thread) =
                server::startup::start_native(native, snapshot).context("engine startup")?;
            *_worker = Some(thread);
            Backend::Native(router)
        }
        "http" => Backend::Http(port),
        "replay" => Backend::Replay(serde_json::from_slice(&fs::read(
            replay.context("--replay FILE required")?,
        )?)?),
        _ => bail!("unknown backend"),
    };
    if command == "doctor" {
        let config = tokio::time::timeout(Duration::from_secs(5), backend.config())
            .await?
            .unwrap_or(Value::Null);
        let mode = if opts.experiments.shadow_enabled() {
            "shadow"
        } else {
            "disabled"
        };
        println!(
            "{}",
            json!({"schema":1,"backend":kind,"engine":config,"sandbox_installed":Path::new("/usr/bin/bwrap").exists(),"controller":mode,"native_build":cfg!(feature="native"),"blink_build":cfg!(feature="blink")})
        );
        return Ok(());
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
        media::attach(&mut db, &mut s, path)?;
    }
    let interactive = screen.enabled(json_mode);
    let lines = experiments::Lines::new(
        !interactive && command == "chat" && opts.experiments.draft_prefill && backend.is_native(),
    )?;
    let mut chat = chat::Chat {
        db,
        s,
        backend,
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
        return ui::run(chat, screen, session).await;
    }
    let mut seq = 0;
    loop {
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
        let data = match outcome {
            Ok(data) => data,
            Err(e) if command == "chat" => {
                // What the store holds is what a restart would continue from.
                chat.recover()?;
                if json_mode {
                    println!(
                        "{}",
                        json!({"schema":1,"session":chat.db.session_name(),"branch":chat.db.branch,"commit":chat.db.head,"error":format!("{e:#}")})
                    );
                } else {
                    eprintln!("amd-engine: {e:#}");
                }
                continue;
            }
            Err(e) => return Err(e),
        };
        if chat.opts.diagnostics {
            controls::report(status_only || line == "/status", &data);
        }
        let row = json!({"schema":1,"session":chat.db.session_name(),"branch":chat.db.branch,"commit":chat.db.head,"data":data});
        if json_mode {
            println!("{row}")
        } else {
            if let Some(text) = data["answer"].as_str() {
                println!("{}", ui::clean(text))
            }
            if let Some(review) = data.get("control_review") {
                println!("{}", serde_json::to_string_pretty(review)?);
            }
            if let Some(error) = data["control_review_error"].as_str() {
                eprintln!("Settings review failed · {}", ui::clean(error));
            }
            if let Some(diff) = data["diff"].as_str() {
                if command != "diff" || std::io::IsTerminal::is_terminal(&std::io::stdout()) {
                    print!("{}", ui::clean(diff));
                } else {
                    print!("{diff}");
                }
                if let Some(command) = data["pick"].as_str() {
                    println!("Check and import into this isolated branch with {command}");
                }
            }
            if data.get("diff").is_none() || data.get("status").is_some() {
                println!(
                    "{}",
                    serde_json::to_string_pretty(data.get("status").unwrap_or(&data))?
                );
            }
        }
        if command != "chat" {
            break;
        }
    }
    Ok(())
}
