//! Live input is opt-in. The same current-thread driver owns the job and
//! the session journal. Model output never goes through the input router.
use super::*;
use std::collections::VecDeque;
mod control;
mod delivery;
pub(crate) use delivery::RECEIPT;
mod followup;
mod handoff;
pub(crate) use handoff::{boundary, refresh_model, requested, switching, transferring};
#[cfg(feature = "h20-demo")]
mod demo;
mod plan;
mod router;
pub mod side;
use chat::Chat;
pub(crate) use plan::Plan;
use plan::{Journal, Phase};

use router::{Intent, Mode};
use std::rc::Rc;
use tokio::sync::mpsc;

pub type Input = mpsc::Receiver<std::io::Result<String>>;
tokio::task_local! { static ACTIVE: Rc<Journal>; }

pub(crate) fn position() -> Option<(i64, u64)> {
    ACTIVE.try_with(|j| (j.job, j.plan.borrow().revision)).ok()
}

pub fn enabled() -> bool {
    router::mode().is_some()
}
/// A full terminal queue must still pass controls, including STOP and STEER.
/// Use the same rules as delivery for separate tasks in natural language.
pub fn adds_work(line: &str) -> bool {
    line.trim().starts_with("/before ")
        || router::route(line, router::mode().unwrap_or(Mode::Explicit), false)
            .iter()
            .any(|(intent, _)| matches!(intent, Intent::Queue | Intent::Append))
}

pub fn accepts(line: &str) -> bool {
    #[cfg(feature = "h20-demo")]
    if enabled() && line.starts_with("/h20-demo ") {
        return true;
    }
    enabled()
        && (!chat::command_line(line)
            || matches!(
                line.split_whitespace().next(),
                Some("/run" | "/check" | "/resume" | "/live-resume")
            )
            || (line.starts_with("/model-switch ")
                && line.split_whitespace().any(|arg| arg == "--apply")))
}

pub fn capture(id: i64, req: &Value, config: &Value) -> Option<tokio::sync::watch::Sender<bool>> {
    ACTIVE
        .try_with(|j| {
            if req["metadata"]["branch_id"] != j.branch {
                return None;
            }
            let (admit, ready) = tokio::sync::watch::channel(false);
            j.snapshot
                .replace(Some(side::Snapshot::current(id, req, config, ready)));
            (config["h20_side"] == true && req["stream"] == true).then_some(admit)
        })
        .ok()
        .flatten()
}

pub(crate) use control::{automatic_step, stopped};
pub use control::{correct, stale};

async fn notice(j: &Journal, id: u64, state: &str, text: &str) {
    events::emit(
        &json!({"branch_id":j.branch,"session_id":j.session}),
        "live",
        || delivery::detail(j, id, state, text),
    )
    .await;
}

pub fn latest(db: &Store, arg: &str) -> Result<Value> {
    Journal::latest(
        db,
        if arg.is_empty() {
            None
        } else {
            Some(arg.parse()?)
        },
    )
}

async fn work(chat: &mut Chat, line: &str, j: &Journal) -> Result<Value> {
    #[cfg(feature = "h20-demo")]
    if let Some(demo) = &j.demo {
        return demo.run(j, chat).await;
    }
    let mut command = if j.floor > 0 {
        format!("/run {}", j.plan.borrow().steps[j.active.get()].instruction)
    } else {
        line.to_owned()
    };
    loop {
        let id = j.active.get();
        notice(
            j,
            j.message(id),
            "started",
            &format!("Job {} step {id} started", j.job),
        )
        .await;
        if j.stopped() {
            j.complete(Phase::Cancelled, chat.db.head)?;
            bail!("job stopped before dispatch")
        }
        let checks = chat.s.tests.len();
        let result = chat.execute("chat", &command, None, false).await;
        if j.switch.direct.replace(false) && result.is_ok() {
            j.switch.next.replace(Some(chat.backend.clone()));
        }
        handoff::settle(chat, j).await;
        // An invalid or timed-out tool check can leave the final model
        // answer looking successful while its evidence is unverified.
        let unverified =
            chat.s.tests.len() > checks && chat.db.status(&chat.s)["result"] != "check passed";
        let phase = match &result {
            _ if chat.s.pending.is_some() => Phase::Unknown,
            _ if j.stopped() => Phase::Cancelled,
            Err(_) => Phase::Failed,
            Ok(data)
                if unverified
                    || data["passed"] == false
                    || data["valid"] == false
                    || chat.s.ending.is_some()
                    || data["status"]["result"] == "check failed" =>
            {
                Phase::Failed
            }
            _ => Phase::Completed,
        };
        j.pins.replace(chat.s.pin_copy());
        j.complete(phase, chat.db.head)?;
        notice(j, j.message(id), "settled", &format!("Step {id} {phase:?}")).await;
        if result.is_err() || chat.s.pending.is_some() {
            return result;
        }
        let Some((_, text)) = j.next()? else {
            let mut out = result?;
            out["live"] = j.summary();
            return Ok(out);
        };
        // The text is always a user turn. Never reparse a queued slash
        // command, a side answer or an extracted tool argument.
        command = if j.plan.borrow().steps[j.active.get()].intent == Intent::Pin {
            text
        } else {
            format!("/run {text}")
        };
    }
}

struct Driver {
    j: Rc<Journal>,
    cancel: PathBuf,
    backend: Backend,
    mode: Mode,
    number: u64,
    start: Instant,
    queue: VecDeque<(u64, String)>,
    thread: side::Thread,
    timeout: Duration,
}

impl Driver {
    fn status(&self) -> Result<String> {
        let (head,kind,raw):(i64,String,String)=self.j.db.query_row(
            "SELECT r.head,e.kind,r.summary FROM reports r JOIN events e ON e.seq=r.head WHERE r.branch=?",
            [&self.j.branch],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        let data: Value = serde_json::from_str(&raw)?;
        Ok(format!(
            "Job {} · {} ms · {kind} #{head} · {} · pending {} · {}",
            self.j.job,
            self.start.elapsed().as_millis(),
            data["result"].as_str().unwrap_or("unknown"),
            data["pending"],
            self.j.summary()
        ))
    }

    async fn input(&mut self, delivery: delivery::Routed) -> Result<bool> {
        let line = delivery.line.as_str();
        let number = delivery.number;
        if let Some(target) = line.strip_prefix("/model-switch ") {
            ensure!(!self.j.stopped(), "job stopped");
            #[cfg(feature = "h20-demo")]
            if let Some(demo) = &self.j.demo {
                demo.check_switch(&self.j)?;
            }
            self.j.switch.request(number, target)?;
            self.j.snapshot.take();
            notice(
                &self.j,
                number,
                "switch_pending",
                "Model switch requested. Waiting for the current tool boundary.",
            )
            .await;
            return Ok(true);
        }
        if line == "/side-cancel" {
            notice(
                &self.j,
                number,
                "cancelled",
                "Current side request cancelled",
            )
            .await;
            return Ok(true);
        }
        if let Some(id) = line.strip_prefix("/withdraw ") {
            self.j.cancel(id.parse()?)?;
            #[cfg(feature = "h20-demo")]
            if let Some(demo) = &self.j.demo {
                demo.withdrawn();
            }
            notice(
                &self.j,
                number,
                "cancelled",
                &format!("Step {id} withdrawn"),
            )
            .await;
            return Ok(false);
        }
        if line == "/live-plan" {
            notice(&self.j, number, "plan", &self.j.summary().to_string()).await;
            return Ok(false);
        }
        #[cfg(feature = "h20-demo")]
        if let Some(demo) = &self.j.demo {
            let response = demo.input(&self.j, number, line)?;
            notice(&self.j, number, "plan", &response).await;
            return Ok(false);
        }
        if let Some(arg) = line.strip_prefix("/before ") {
            let (step, text) = arg.split_once(' ').context("expected /before STEP TEXT")?;
            ensure!(
                !text.trim().is_empty() && !chat::command_line(text.trim()),
                "expected an instruction"
            );
            followup::check(text, self.thread.discussed, self.j.has_check)?;
            let id = self.j.write(|p| p.before(number, step.parse()?, text))?;
            notice(
                &self.j,
                number,
                "pending",
                &format!("Step {id} saved before step {step}"),
            )
            .await;
            return Ok(false);
        }
        for (part, (intent, value)) in delivery.parts.into_iter().enumerate() {
            let text = value.as_str();
            let id = number + part as u64;
            let shadow = self.mode == Mode::Shadow
                && !chat::command_line(line)
                && !matches!(intent, Intent::Stop | Intent::Status);
            if shadow {
                notice(
                    &self.j,
                    id,
                    "shadow",
                    &format!("Shadow {intent:?}. Use an explicit command to apply."),
                )
                .await;
                continue;
            }
            match intent {
                Intent::Stop => {
                    self.queue.clear();
                    let mut text = String::from(
                        "Dispatch locked. Cancellation requested. Started effects may remain.",
                    );
                    if let Err(e) = self.j.stop() {
                        text.push_str(&format!(
                            " STOP not saved: {e:#}. Inspect /live-plan before retry."
                        ));
                    }
                    if let Err(e) = fs::write(&self.cancel, "cancel") {
                        text.push_str(&format!(" Could not write cancel file: {e}."));
                    }
                    notice(&self.j, id, "stopped", &text).await;
                    return Ok(true);
                }
                Intent::Status => notice(&self.j, id, "status", &self.status()?).await,
                Intent::Side => {
                    ensure!(
                        !self.j.stopped() && self.queue.len() < 8 && text.len() <= 16384,
                        "side queue unavailable or question too long"
                    );
                    self.thread.discussed = true;
                    self.queue.push_back((id, text.to_owned()));
                    let message = if self.waiting() {
                        "Side queued until Main completes"
                    } else {
                        "Side question received"
                    };
                    notice(&self.j, id, "side", message).await;
                }
                Intent::Clarify => {
                    notice(
                        &self.j,
                        id,
                        "clarify",
                        "Please specify /btw, /steer, /append or /queue. No action taken.",
                    )
                    .await
                }
                _ => {
                    if intent == Intent::Pin {
                        self.j.preview(Some((id, text)))?;
                    } else if let Err(e) =
                        followup::check(text, self.thread.discussed, self.j.has_check)
                    {
                        notice(&self.j, id, "refused", &e.to_string()).await;
                        continue;
                    }
                    let step = self.j.enqueue(id, intent, text)?;
                    notice(
                        &self.j,
                        id,
                        "pending",
                        &format!("{intent:?} step {step} saved"),
                    )
                    .await;
                }
            }
        }
        Ok(false)
    }

    async fn run(&mut self, chat: &mut Chat, line: &str, input: &mut Input) -> Result<Value> {
        let j = self.j.clone();
        let main = ACTIVE.scope(j.clone(), work(chat, line, &j));
        self.drive(input, main, |_| std::future::ready(())).await
    }
}

pub async fn execute(chat: &mut Chat, line: &str, input: &mut Input) -> Result<Value> {
    let mode = router::mode().context("live mode disabled")?;
    // A follow-up may arrive just after the previous live job settled.
    if chat.db.side_thread.discussed {
        let task = match line.trim().split_once(char::is_whitespace) {
            Some(("/run" | "/resume", arg)) => arg,
            _ => line,
        };
        ensure!(!followup::reference(task), followup::CLARIFY);
    }
    let j = Rc::new(Journal::open(
        &chat.db,
        line,
        &chat.s,
        chat.opts.policy.check.is_some(),
    )?);
    chat.db.side_thread.discussed = false;
    j.switch.direct.set(line.starts_with("/model-switch "));
    if line == "/check" || matches!(history::direct(line), Some(history::Direct::Check)) {
        j.snapshot
            .replace(side::Snapshot::from_state(&chat.db, &chat.opts, Value::Null).ok());
    }
    let number = j
        .plan
        .borrow()
        .seen
        .last()
        .copied()
        .filter(|n| *n != u64::MAX)
        .unwrap_or_default();
    let mut driver = Driver {
        j,
        cancel: chat.db.cancel.clone(),
        backend: chat.backend.clone(),
        mode,
        number,
        start: Instant::now(),
        queue: VecDeque::new(),
        thread: std::mem::take(&mut chat.db.side_thread),
        timeout: Duration::from_secs(chat.opts.seconds),
    };
    let result = driver.run(chat, line, input).await;
    chat.db.side_thread = driver.thread;
    result
}
