//! The engine thread's loop over jobs: one at a time, or two side by side on a decoder with two
//! resident sequences (TODO MA3) — the second starts while the first runs, they share every
//! window while both produce tokens, and a third waits.

#[cfg(feature = "probe4")]
mod probe4;
mod resident;
mod rotation;
mod side;
use super::failure;
use super::run::{Run, Shop, Start, exclusive};
use crate::worker::{Command, Failure, GenStats};
use engine::spec::{Duo, Phase};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

/// Serves `next` and what follows until an unload, an idle timeout or channel closure.
/// `Err` = the engine cannot go on (every job at hand was answered with it, but one still in
/// `next`).
pub(super) fn serve_jobs(
    shop: &mut Shop<'_, '_, '_>,
    rx: &Receiver<Command>,
    next: &mut Option<Command>,
    idle: Option<Duration>,
) -> Result<(), Failure> {
    if shop.dec.seq_count() > 2 {
        return resident::serve(shop, rx, next, idle);
    }
    let mut runs: [Option<Box<Run>>; 2] = [None, None];
    let mut duo = Duo::default();
    let mut owner: Option<String> = None;
    let live = std::env::var("AMD_H20_SIDE").as_deref() == Ok("1");
    // test switches (TODO MA3): the cap of a prompt chunk beside a running generation, and from how
    // many tokens on a generation shares the card with the prompt behind it
    let var = |k: &str| std::env::var(k).ok().and_then(|v| v.parse().ok());
    if let Some(n) = var("DUO_CHUNK") {
        duo.chunk = n;
    }
    let override_long = var("DUO_LONG");
    if let Some(n) = override_long {
        duo.long = n;
    }
    let fatal = |runs: &mut [Option<Box<Run>>; 2], f: Failure| {
        for r in runs.iter_mut().filter_map(Option::take) {
            r.fail(&f);
        }
        Err(f)
    };
    loop {
        let active = runs.iter().flatten().count();
        // a job to take up: wait for one when idle, look for one when a sequence is free
        if next.is_none() {
            *next = match active {
                0 => match idle {
                    Some(d) => match rx.recv_timeout(d) {
                        Ok(cmd) => Some(cmd),
                        Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                            return Ok(());
                        }
                    },
                    None => match rx.recv() {
                        Ok(cmd) => Some(cmd),
                        Err(_) => return Ok(()),
                    },
                },
                1 if live
                    || shop.dec.seq_count() >= 2
                    || engine::decode::pf_batch() > engine::decode::pf_max() =>
                {
                    rx.try_recv().ok()
                }
                _ => None,
            };
        }
        #[cfg(feature = "probe4")]
        if matches!(next, Some(Command::Probe4(_))) {
            let Some(Command::Probe4(job)) = next.take() else {
                unreachable!()
            };
            if active != 0
                || !live
                || !shop.opt.side_enabled()
                || Some(job.owner.as_str()) != owner.as_deref()
            {
                job.finish(Err(Failure::Unavailable(
                    "busy or stale private owner".into(),
                )));
            } else {
                probe4::serve(shop, job)?;
            }
            continue;
        }
        let running = runs.iter().flatten().next();
        // Keep an unload at the head of the queue until all runs have drained.
        // Leave it in `next` for the worker to acknowledge after teardown.
        if matches!(next.as_ref(), Some(Command::Unload { done, .. }) if done.is_closed()) {
            next.take();
        }
        let ready = match next.as_ref() {
            Some(Command::Unload { .. }) if active == 0 => return Ok(()),
            Some(Command::Gen(job)) => {
                job.cancel.load(Ordering::Relaxed)
                    || running.is_none_or(|r| {
                        // Let the first prompt create its checkpoints before starting a second one.
                        active == 1
                            && (job.req.side().is_some() || shop.dec.seq_count() >= 2)
                            && !r.exclusive()
                            && r.gen_.as_ref().is_some_and(|g| {
                                g.phase() != Phase::Prompt
                                    || (job.req.side().is_some() && g.side_ready())
                            })
                            && !exclusive(&job.req)
                    })
            }
            _ => false,
        };
        if ready && let Some(Command::Gen(job)) = next.take() {
            if job.cancel.load(Ordering::Relaxed) {
                job.sink.finish(Ok(GenStats::default()));
                continue;
            }
            if let Some(limit) = job.req.side() {
                if owner.is_none() {
                    job.sink.finish(Err(Failure::SideCheckpoint(
                        "no resident side snapshot".into(),
                    )));
                    continue;
                }
                if owner.as_ref() != job.req.scope.as_ref().map(|s| &s.owner) {
                    job.sink.finish(Err(Failure::Unavailable(
                        "side snapshot belongs to another session or expired".into(),
                    )));
                    continue;
                }
                let main = runs.iter_mut().flatten().next().map(Box::as_mut);
                if let Err(e) = side::serve(shop, job, limit, main) {
                    return fatal(&mut runs, e);
                }
                // A main round may have completed while Side was running.
                for slot in &mut runs {
                    if let Some(r) = slot
                        && r.done()
                    {
                        match r.stage_done(shop, &mut duo, &[]) {
                            Ok(true) => *slot = None,
                            Ok(false) => {}
                            Err(e) => return fatal(&mut runs, failure(e)),
                        }
                    }
                }
                continue;
            }
            let scope = job.req.scope.as_ref().map(|s| s.owner.clone());
            let beside = running.and_then(|r| r.gen_.as_ref());
            match Run::start(shop, job, beside.as_slice()) {
                Start::Run(r) => {
                    owner = scope;
                    let free = runs.iter().position(Option::is_none).unwrap();
                    runs[free] = Some(r);
                }
                Start::Refused => owner = None,
                Start::Fatal(f) => return fatal(&mut runs, f),
            }
        }
        let [a, b] = &mut runs;
        let stepped = match (a.as_mut(), b.as_mut()) {
            (Some(x), Some(y)) => {
                let siblings = x
                    .swarm_pair
                    .zip(y.swarm_pair)
                    .is_some_and(|(a, b)| a.siblings(b));
                let priority = siblings && override_long.is_none();
                let (gx, gy) = (x.gen_.as_ref().unwrap(), y.gen_.as_ref().unwrap());
                let [a, b] = duo.selection(gx, gy, priority);
                let ids = [gx.seq(), gy.seq()];
                let selected = if !a {
                    &ids[1..]
                } else if !b {
                    &ids[..1]
                } else {
                    &ids[..]
                };
                let width =
                    if (a && gx.phase() == Phase::Rounds) || (b && gy.phase() == Phase::Rounds) {
                        selected.len()
                    } else {
                        0
                    };
                let start = std::time::Instant::now();
                if a {
                    x.selected(width, selected, Duration::ZERO);
                }
                if b {
                    y.selected(width, selected, Duration::ZERO);
                }
                let paired = x.with(|gx, hx, _| {
                    y.with(|gy, hy, _| {
                        duo.step_scheduled(shop.dec, shop.sess, (gx, hx), (gy, hy), priority)
                    })
                });
                if let Ok(both) = &paired {
                    let elapsed = start.elapsed();
                    if a {
                        x.completed_step(elapsed, *both);
                    }
                    if b {
                        y.completed_step(elapsed, *both);
                    }
                }
                if siblings && matches!(paired, Ok(true)) {
                    x.sibling_rounds += 1;
                    y.sibling_rounds += 1;
                }
                paired.map(|_| ())
            }
            (Some(x), None) | (None, Some(x)) => {
                let waiting = matches!(next.as_ref(), Some(Command::Gen(_)));
                let g = x.gen_.as_ref().unwrap();
                let start = std::time::Instant::now();
                x.selected(
                    usize::from(g.phase() == Phase::Rounds),
                    &[g.seq()],
                    Duration::ZERO,
                );
                let result = x.with(|g, h, cold| {
                    duo.step_pending(shop.dec, cold.unwrap_or(&mut *shop.sess), g, h, waiting)
                });
                if result.is_ok() {
                    x.completed_step(start.elapsed(), false);
                }
                result
            }
            (None, None) => continue,
        };
        if let Err(e) = stepped {
            // the decoder's state is unknown: unload, and `run` refuses what follows
            return fatal(&mut runs, failure(e));
        }
        for i in 0..2 {
            if !runs[i].as_ref().is_some_and(|r| r.done()) {
                continue;
            }
            let (mine, rest) = if i == 0 {
                let (x, y) = runs.split_at_mut(1);
                (&mut x[0], &y[0])
            } else {
                let (x, y) = runs.split_at_mut(1);
                (&mut y[0], &x[0])
            };
            let other = rest.as_ref().and_then(|r| r.gen_.as_ref());
            match mine
                .as_mut()
                .unwrap()
                .stage_done(shop, &mut duo, other.as_slice())
            {
                Ok(true) => *mine = None,
                Ok(false) => {}
                Err(e) => return fatal(&mut runs, failure(e)),
            }
        }
    }
}
