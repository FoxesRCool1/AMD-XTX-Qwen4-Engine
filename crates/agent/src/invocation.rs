//! Parse and validate the command before touching a session or starting an engine.
use super::*;

pub(super) struct Invocation<'a> {
    pub root: &'a str,
    pub opts: Options,
    pub setup: route::Setup,
    pub offline: bool,
    pub direct: bool,
    pub target: Target<'a>,
    pub action: Action<'a>,
}

pub(super) struct Target<'a> {
    pub kind: &'a str,
    pub port: u16,
    explicit_port: bool,
    pub adapter: Option<backend::Format>,
    replay: Option<&'a str>,
    native: Vec<String>,
}

pub(super) struct Action<'a> {
    pub command: &'a str,
    pub session: &'a str,
    pub task: String,
    pub keep: Option<usize>,
    pub collect: bool,
    pub screen: ui::Flags,
    pub json_mode: bool,
    pub probe_json: bool,
    pub calibrate: bool,
    pub no_tools: bool,
    pub render: backend::Render,
}

pub(crate) fn defaults() -> Options {
    Options {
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
    }
}

pub(super) fn parse(args: &[String]) -> Result<Invocation<'_>> {
    let mut command = args[0].as_str();
    let mut args = args[1..].iter();
    let models = if command == "models" {
        command = "doctor";
        match args.next().map(String::as_str) {
            Some(op @ ("inspect" | "doctor" | "calibrate")) => Some(op),
            _ => bail!("models list|inspect|doctor|calibrate"),
        }
    } else {
        None
    };
    let (mut root, mut session, mut kind, mut port) = (".", "default", "http", 8090u16);
    let mut opts = defaults();
    let mut direct = false;
    let mut setup = route::Setup::default();
    let mut keep = None;
    let mut collect = false;
    let mut native = Vec::<String>::new();
    let mut json_mode = false;
    let mut screen = ui::Flags::default();
    let mut offline = false;
    let mut replay = None;
    let mut adapter = None;
    let mut probe_json = false;
    let mut calibrate = models == Some("calibrate");
    let mut render = backend::Render::default();
    let mut no_tools = false;
    let mut task = vec![];
    let mut seen = std::collections::HashSet::new();
    while let Some(a) = args.next() {
        if a.starts_with("--") && !matches!(a.as_str(), "--attach" | "--feature") {
            ensure!(seen.insert(a), "duplicate option {a}");
        }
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
            "--apply" if matches!(command, "gc" | "migrate" | "model-switch") => collect = true,
            "--dry-run" if matches!(command, "migrate" | "model-switch") => {}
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
            "--no-tools" => no_tools = true,
            "--calibrate" if command == "doctor" && models.is_none() => calibrate = true,
            "--probe-json" if command == "doctor" && models != Some("inspect") => probe_json = true,
            "--adapter" | "--profile" => {
                ensure!(adapter.is_none(), "choose either --profile or --adapter");
                adapter = Some(val()?.parse()?);
            }
            "--render" => render = val()?.parse()?,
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
            "--direct-intents" => direct = true,
            x if setup.option(x, &mut val)? => {}
            x if x.starts_with('-') => bail!("unknown option {x}"),
            _ => task.push(a),
        }
    }

    ensure!(
        !(collect && seen.iter().any(|a| a.as_str() == "--dry-run")),
        "choose either --dry-run or --apply"
    );
    let task = task.into_iter().cloned().collect::<Vec<_>>().join(" ");
    ensure!(
        models.is_none() || task.is_empty(),
        "unexpected models argument"
    );
    let target = Target {
        kind,
        port,
        explicit_port: seen.iter().any(|x| x.as_str() == "--port"),
        adapter,
        replay,
        native,
    };
    ensure!(
        !(calibrate && probe_json),
        "choose either --calibrate or --probe-json"
    );
    screen.empty_project = screen.tui
        && !no_tools
        && adapter != Some(backend::Format::Messages)
        && !seen.iter().any(|a| a.as_str() == "--mode");
    validate(command, &opts, &target)?;
    if command == "model-switch" {
        ensure!(
            kind == "http" && !task.contains("--"),
            "run model-switch PORT [engine|messages] [--dry-run|--apply]"
        );
        handoff::Request::parse(&task)?;
    }
    Ok(Invocation {
        root,
        opts,
        setup,
        offline,
        direct,
        target,
        action: Action {
            command,
            session,
            task,
            keep,
            collect,
            screen,
            json_mode,
            probe_json,
            calibrate,
            no_tools,
            render,
        },
    })
}

fn validate(command: &str, opts: &Options, target: &Target<'_>) -> Result<()> {
    let kind = target.kind;
    ensure!(
        kind == "http" || target.adapter.is_none(),
        "--adapter requires --backend http"
    );
    let native = &target.native;
    ensure!(
        opts.tokens > 0
            && opts.per_call > 0
            && opts.per_call <= budget::MAX_OUTPUT
            && (1..=86400).contains(&opts.seconds)
            && opts.rounds <= 1024,
        "invalid budget"
    );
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
    ensure!(
        !opts.policy.remote || opts.attachments.is_empty(),
        "no task attachments"
    );
    ensure!(
        opts.attachments.is_empty() || matches!(command, "run" | "chat" | "resume"),
        "--attach needs run, chat or resume"
    );
    Ok(())
}

impl Action<'_> {
    pub fn status_only(&self, opts: &Options) -> bool {
        let (command, task) = (self.command, &self.task);
        matches!(command, "status" | "correct")
            || (command == "btw" && history::status_question(task))
            || (command == "run"
                && !opts.reference
                && !opts.policy.remote
                && history::status_question(task)
                && opts.attachments.is_empty())
    }

    pub fn open(
        &self,
        root: &Path,
        opts: &Options,
        status_only: bool,
        notes: &mut Vec<String>,
    ) -> Result<Option<(Store, session::State)>> {
        let (command, task, session, collect) =
            (self.command, &self.task, self.session, self.collect);
        Ok(if command == "doctor" {
            None
        } else {
            Some(Store::open(
                root,
                session,
                !status_only
                    && (command != "model-switch" || collect)
                    && !matches!(
                        command,
                        "status" | "cancel" | "diff" | "btw" | "tree" | "recall" | "context"
                    ),
                session::Projection::for_command(command, task, status_only, collect)?,
                (command == "btw" && !status_only).then(|| Duration::from_secs(opts.seconds)),
                &mut |note| {
                    eprintln!("agent: {note}");
                    notes.push(note.to_owned());
                },
            )?)
        })
    }
}

impl Target<'_> {
    pub fn connect(
        self,
        fast: bool,
        _checkpoint: bool,
        _store: Option<&(Store, session::State)>,
        _worker: &mut Option<std::thread::JoinHandle<()>>,
    ) -> Result<Backend> {
        if !fast
            && let Some((store, _)) = _store
            && let Some((_, selection)) = store.selection()?
        {
            ensure!(
                self.kind == "http"
                    && (!self.explicit_port || self.port == selection.port.get())
                    && self
                        .adapter
                        .is_none_or(|a| selection.adapter.parse().ok() == Some(a)),
                "session bound to 127.0.0.1:{}, run model-switch to change it",
                selection.port
            );
            return selection.reconnect(false);
        }
        let Self {
            explicit_port: _,
            kind,
            port,
            adapter,
            replay,
            native: _native,
        } = self;
        Ok(match if fast { "http" } else { kind } {
            #[cfg(feature = "native")]
            "native" => {
                let snapshot = if _checkpoint {
                    let (db, _) = _store.context("missing session")?;
                    Some(db.checkpoint()?)
                } else {
                    None
                };
                Backend::spawn(_native, snapshot, _worker)?
            }
            "http" => Backend::http_adapter(port, adapter),
            "replay" => Backend::replay(serde_json::from_value(wire::parse(&fs::read(
                replay.context("--replay FILE required")?,
            )?)?)?),
            _ => bail!("unknown backend"),
        })
    }
}

#[cfg(test)]
mod tests;
