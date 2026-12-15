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
mod check;
mod context;
mod controls;
mod experiments;
mod history;
mod media;
mod runtime;
mod session;
pub mod storage;
mod swarm;
mod tools;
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
        seed: 11,
        stable_tool_results: false,
        diagnostics: false,
        reference: false,
        experiments: Default::default(),
        attachments: vec![],
    };
    let mut keep = None;
    let mut collect = false;
    let mut native = Vec::<String>::new();
    let mut json_mode = false;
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
                ensure!(matches!(e, "off" | "low" | "high" | "xhigh"), "bad effort");
                opts.effort = Some(e.into());
            }
            "--task-pipe" => {
                ensure!(command == "run", "requires run");
                opts.policy.remote = true;
                json_mode = true;
            }
            "--checkpoint" => opts.experiments.checkpoint = true,
            "--tool-overlap" => opts.experiments.overlap = true,
            "--stable-tool-results" => opts.stable_tool_results = true,
            "--draft-context" => opts.experiments.draft_context = true,
            "--draft-prefill" => opts.experiments.draft_prefill = true,
            #[cfg(feature = "blink")]
            "--shadow" => opts.experiments.set_shadow(Path::new(val()?)),
            "--offline" => offline = true,
            "--diagnostics" => opts.diagnostics = true,
            "--spec" => native.extend([a.clone(), val()?.into()]),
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
    let mut backend = match if fast { "http" } else { kind } {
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
    let mut lines = experiments::Lines::new(
        command == "chat" && opts.experiments.draft_prefill && backend.is_native(),
    )?;
    let mut draft: Option<experiments::Draft> = None;
    loop {
        let line = if command == "chat" {
            let Some(line) = lines.next().await? else {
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
        let (cmd, arg) = line.split_once(' ').unwrap_or((&line, ""));
        // An interactive session survives a failed line: report it and read the next one.
        let outcome: Result<Value> = async {
            let previous = draft.take();
            opts.experiments.expected = None;
            opts.experiments.prepared = None;
            let mut submitted = String::new();
            if cmd == "/submit" {
                ensure!(arg.is_empty(), "use /draft to edit before /submit");
                let value = previous.context("no draft")?;
                if !value.ids.is_empty() {
                    opts.experiments.expected = Some(value.ids);
                }
                opts.experiments.prepared = value.prepared;
                submitted = value.text;
            }
            let mut job = Job {
                opt: &opts,
                db: &mut db,
                s: &mut s,
                backend: &mut backend,
            };
            Ok(match cmd {
                "/draft" if command == "chat" => lines.draft(&mut job, arg, &mut draft).await?,
                "/submit" => job.message(&submitted).await?,
                "/status" => db.status(&s),
                "/diff" => job.diff(arg)?,
                "/pick" => job.pick(arg).await?,
                "/correct" if command == "correct" => db.correct(arg)?,
                "/cancel" => db.cancel()?,
                "/apply" if command == "apply" => db.apply(&mut s, &root, arg)?,
                "/gc" if command == "gc" => db.collect(keep, collect)?,
                "/btw" => {
                    tokio::time::timeout(Duration::from_secs(opts.seconds), job.side(arg)).await??
                }
                "/check" => job.check_with_cancel(None).await?,
                "/swarm" | "/swarm2" => job.swarm(&root, arg, cmd == "/swarm2").await?,
                "/attach" => media::attach(&mut db, &mut s, Path::new(arg))?,
                "/compact" => job.compact().await?,
                "/run" => job.message(arg).await?,
                "/resume" if arg.trim().is_empty() => job.run(
                    "Continue the unfinished task. Inspect current state before further changes.",
                    false,
                ).await?,
                "/resume" => job.message(arg).await?,
                _ if !line.starts_with('/') => job.message(&line).await?,
                _ => job.history(cmd, arg)?,
            })
        }
        .await;
        let data = match outcome {
            Ok(data) => data,
            Err(e) if command == "chat" => {
                // What the store holds is what a restart would continue from.
                s = db.load(db.head, false)?;
                if json_mode {
                    println!(
                        "{}",
                        json!({"schema":1,"session":session,"branch":db.branch,"commit":db.head,"error":format!("{e:#}")})
                    );
                } else {
                    eprintln!("amd-engine: {e:#}");
                }
                continue;
            }
            Err(e) => return Err(e),
        };
        if opts.diagnostics {
            controls::report(status_only || cmd == "/status", &data);
        }
        let row =
            json!({"schema":1,"session":session,"branch":db.branch,"commit":db.head,"data":data});
        if json_mode {
            println!("{row}")
        } else {
            if let Some(text) = data["answer"].as_str() {
                println!("{text}")
            }
            if let Some(diff) = data["diff"].as_str() {
                print!("{diff}");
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
