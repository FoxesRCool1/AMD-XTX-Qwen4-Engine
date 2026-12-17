//! One dispatcher for scripts, line chat and the terminal.
use super::*;
pub struct Chat {
    pub db: Store,
    pub s: session::State,
    pub backend: Backend,
    pub default_http: Option<(u16, Option<backend::Format>)>,
    pub opts: Options,
    pub initial: Options,
    pub root: PathBuf,
    pub lines: experiments::Lines,
    pub draft: Option<experiments::Draft>,
    pub engine: control::Engine,
    pub mcp: mcp::Registry,
    pub skills: skills::Skills,
}
// A leading absolute path is ordinary prompt text. A single slash word
// stays local even when it is misspelled.
pub(crate) fn command_line(line: &str) -> bool {
    line.split_whitespace()
        .next()
        .and_then(|word| word.strip_prefix('/'))
        .is_some_and(|word| !word.contains('/'))
}

impl Chat {
    pub(crate) fn reset_model(&mut self) {
        self.draft = None;
        self.opts.experiments.expected = None;
        self.opts.experiments.prepared = None;
        self.opts.policy.control = Default::default();
        self.engine = Default::default();
    }
    pub fn recover(&mut self) -> Result<()> {
        self.s = self.db.load(self.db.head, false)?;
        Ok(())
    }
    pub async fn execute(
        &mut self,
        command: &str,
        line: &str,
        keep: Option<usize>,
        collect: bool,
    ) -> Result<Value> {
        self.opts.policy.control = Default::default();
        self.opts.policy.control.revision = self.engine.rev;
        self.opts.policy.skill = None;
        self.prior_settings();
        let line = if command_line(line) {
            line.trim_start()
        } else {
            line
        };
        if line.split_whitespace().next() == Some("/model-switch") {
            let mut req = handoff::Request::parse(line["/model-switch".len()..].trim())?;
            if command == "model-switch" {
                req.apply = collect;
            }
            let mut job = Job {
                db: &mut self.db,
                s: &mut self.s,
                backend: &mut self.backend,
                opt: &self.opts,
            };
            let report = job.change_model(req, None).await?;
            if req.apply {
                self.reset_model();
            }
            return Ok(report);
        }
        let mut data = self.dispatch(command, line, keep, collect).await?;
        if self.opts.policy.control_tools || self.opts.policy.route.on() {
            // The turn is already committed. A failed follow-up cannot undo it.
            match self
                .engine
                .handoff(&self.db, &self.s, &self.backend, &self.opts)
                .await
            {
                Ok(Some(review)) => data["control_review"] = review,
                Err(e) => data["control_review_error"] = json!(format!("{e:#}")),
                Ok(None) => {}
            }
        }
        Ok(data)
    }

    async fn dispatch(
        &mut self,
        command: &str,
        line: &str,
        keep: Option<usize>,
        collect: bool,
    ) -> Result<Value> {
        let (cmd, arg) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let Self {
            db,
            s,
            backend,
            opts,
            draft,
            engine,
            ..
        } = self;
        let previous = draft.take();
        opts.experiments.expected = None;
        opts.experiments.prepared = None;
        if (command == "chat" || matches!(cmd, "/engine" | "/effort" | "/model" | "/profile"))
            && let Some(data) = engine.command(line, db, s, backend, opts).await?
        {
            return Ok(data);
        }
        if let Some(data) = self.intent(cmd, arg, line).await? {
            return Ok(data);
        }
        let task = match cmd {
            "/plan" | "/review" | "/run" | "/resume" | "/draft" => Some(arg),
            "/submit" => previous.as_ref().map(|d| d.text.as_str()),
            _ if !command_line(line) => Some(line),
            _ => None,
        };
        if let Some(text) =
            task.filter(|t| matches!(cmd, "/plan" | "/review") || !history::status_question(t))
        {
            let trust = self.opts.policy.trust;
            self.opts.policy.skill = self.skills.prompt(&self.root, trust, text)?;
        }
        if command == "chat"
            && let Some(data) = self.action(cmd, arg, line).await?
        {
            return Ok(data);
        }
        let Self {
            db,
            s,
            backend,
            opts,
            root,
            lines,
            draft,
            ..
        } = self;
        let mut submitted = String::new();
        if cmd == "/submit" {
            ensure!(arg.is_empty(), "use /draft to edit before /submit");
            let value = previous.context("no draft")?;
            ensure!(
                value.source == db.head && db.branch_head(&db.branch)? == value.source,
                "draft stale, resubmit the current task"
            );
            if let Some(binding) = value.binding {
                opts.experiments.expected = Some((binding, value.ids));
            }
            opts.experiments.prepared = value.prepared;
            submitted = value.text;
        }
        let mut job = Job {
            opt: opts,
            db,
            s,
            backend,
        };
        Ok(match cmd {
            "/draft" if command == "chat" => lines.draft(&mut job, arg, draft).await?,
            "/submit" => job.message(&submitted).await?,
            "/status" => db.status(s),
            "/diff" => job.diff(arg)?,
            "/pick" => job.pick(arg).await?,
            "/correct" if command == "correct" => db.correct(arg)?,
            "/cancel" => db.cancel()?,
            "/apply" if command == "apply" => db.apply(s, root, arg)?,
            "/gc" if command == "gc" => db.collect(keep, collect)?,
            "/btw" => {
                tokio::time::timeout(Duration::from_secs(opts.seconds), job.side(arg)).await??
            }
            "/check" => job.check_with_cancel(None).await?,
            "/swarm" | "/swarm2" => job.reviewed_task(root, arg, cmd == "/swarm2").await?,
            "/attach" if arg.starts_with('@') => media::snapshot(db, s, &arg[1..]).await?,
            "/attach" => media::attach(db, s, Path::new(arg)).await?,
            "/compact" => job.compact().await?,
            "/run" => job.message(arg).await?,
            "/resume" if arg.trim().is_empty() => {
                job.run(
                    "Continue the unfinished task. Inspect current state before further changes.",
                    false,
                )
                .await?
            }
            "/resume" => job.message(arg).await?,
            _ if !command_line(line) => job.message(line).await?,
            _ => job.history(cmd, arg)?,
        })
    }
}

impl Job<'_> {
    /// Time the existing harness workflow without depending on its scheduler internals.
    pub(super) async fn reviewed_task(
        &mut self,
        root: &Path,
        task: &str,
        parallel: bool,
    ) -> Result<Value> {
        let before = self.s.counters.generated;
        let started = Instant::now();
        let mut data = self.swarm(root, task, parallel).await?;
        if !self.backend.is_replay() {
            let wall = started.elapsed().as_secs_f64();
            let generated = self.s.counters.generated.saturating_sub(before);
            data["report"]["wall_ms"] = json!(wall * 1000.);
            data["report"]["aggregate_tok_s"] = json!(generated as f64 / wall);
        }
        data["status"] = self.db.status(self.s);
        Ok(data)
    }
}
