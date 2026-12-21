//! Cached text with more than two resident jobs. The decoder owns the
//! device. Only selection, admission and completion operate on N seats.
use super::rotation::{Rotation, Turn};
use super::*;
use engine::spec::Gen;
use std::time::Instant;

type Runs<'w> = [Option<Box<Run<'w>>>];

fn generations<'a, 'w>(runs: &'a Runs<'w>) -> Vec<&'a Gen<'w>> {
    runs.iter()
        .flatten()
        .map(|r| r.gen_.as_ref().unwrap())
        .collect()
}

fn step(
    shop: &mut Shop<'_, '_, '_>,
    runs: &mut Runs<'_>,
    duo: &mut Duo,
    t: &Turn,
) -> gpu::Result<()> {
    let ids = t.seats();
    let start = Instant::now();
    Duo::prepare(shop.dec, shop.sess, &generations(runs), ids)?;
    let switch = start.elapsed();
    let width = if t.prefill { 0 } else { ids.len() };
    let selected = |i: usize| ids.contains(&i);
    for &i in ids {
        runs[i].as_mut().unwrap().selected(width, ids, switch);
    }
    let paired = match *ids {
        [i, j] => {
            let [x, y] = runs.get_disjoint_mut([i, j]).unwrap();
            x.as_mut().unwrap().with(|gx, hx, _| {
                y.as_mut().unwrap().with(|gy, hy, _| {
                    duo.step_scheduled(shop.dec, shop.sess, (gx, hx), (gy, hy), false)
                })
            })?
        }
        [i] => {
            runs[i]
                .as_mut()
                .unwrap()
                .with(|g, h, _| duo.step_pending(shop.dec, shop.sess, g, h, true))?;
            false
        }
        _ => unreachable!(),
    };
    let elapsed = start.elapsed();
    for (i, r) in runs.iter_mut().enumerate() {
        let Some(r) = r else { continue };
        if selected(i) {
            r.completed_step(elapsed, paired);
        } else if t.prefill {
            r.gen_.as_mut().unwrap().wait_for_prefill(elapsed);
        }
    }
    Ok(())
}

fn finish<'w>(
    shop: &mut Shop<'w, '_, '_>,
    runs: &mut Runs<'w>,
    duo: &mut Duo,
    i: usize,
) -> Result<(), Failure> {
    Duo::prepare(shop.dec, shop.sess, &generations(runs), &[i]).map_err(failure)?;
    let mut r = runs[i].take().unwrap();
    match r.stage_done(shop, duo, &generations(runs)) {
        Ok(true) => Ok(()),
        Ok(false) if r.gen_.as_ref().unwrap().seq() == i => {
            runs[i] = Some(r);
            Ok(())
        }
        outcome => {
            let f = outcome
                .err()
                .map(failure)
                .unwrap_or_else(|| Failure::Internal("resident continuation moved".into()));
            r.fail(&f);
            Err(f)
        }
    }
}

fn drive<'w>(
    shop: &mut Shop<'w, '_, '_>,
    runs: &mut Runs<'w>,
    rx: &Receiver<Command>,
    next: &mut Option<Command>,
    idle: Option<Duration>,
) -> Result<(), Failure> {
    let mut duo = Duo::default();
    let mut rotation = Rotation::default();
    loop {
        let active = runs.iter().flatten().count();
        if next.is_none() && active < runs.len() {
            if active == 0 {
                *next = match idle {
                    Some(d) => rx.recv_timeout(d).ok(),
                    None => rx.recv().ok(),
                };
                if next.is_none() {
                    return Ok(());
                }
            } else {
                *next = rx.try_recv().ok();
            }
        }
        match next.as_ref() {
            Some(Command::Unload { done, .. }) if done.is_closed() => {
                next.take();
            }
            Some(Command::Unload { .. }) if active == 0 => return Ok(()),
            #[cfg(feature = "probe4")]
            Some(Command::Probe4(_)) => {
                let Some(Command::Probe4(job)) = next.take() else {
                    unreachable!()
                };
                job.finish(Err(Failure::Unavailable(
                    "private probes cannot rotate".into(),
                )));
            }
            Some(Command::Gen(_)) if active < runs.len() => {
                let Some(Command::Gen(job)) = next.take() else {
                    unreachable!()
                };
                let req = &job.req;
                if job.cancel.load(Ordering::Relaxed) {
                    job.sink.finish(Ok(GenStats::default()));
                } else if exclusive(req)
                    || req.scope.is_some()
                    || req.swarm.is_some()
                    || req.swarm_pair.is_some()
                    || req.checkpoint
                {
                    job.sink.finish(Err(Failure::Unavailable(
                        "resident rotation requires cached text".into(),
                    )));
                } else {
                    let others = generations(runs);
                    if let Err(e) = Duo::prepare(shop.dec, shop.sess, &others, &[]) {
                        let f = failure(e);
                        job.sink.finish(Err(f.clone()));
                        return Err(f);
                    }
                    match Run::start(shop, job, &others) {
                        Start::Run(r) => {
                            let g = r.gen_.as_ref().unwrap();
                            let i = g.seq();
                            if runs.get(i).is_none_or(Option::is_some) {
                                let f = Failure::Internal("resident slot already in use".into());
                                r.fail(&f);
                                return Err(f);
                            }
                            rotation.push(i, g.phase());
                            runs[i] = Some(r);
                        }
                        Start::Refused => {}
                        Start::Fatal(f) => return Err(f),
                    }
                }
            }
            _ => {}
        }
        let Some(t) = rotation.next() else {
            debug_assert!(runs.iter().all(Option::is_none));
            continue;
        };
        step(shop, runs, &mut duo, &t).map_err(failure)?;
        for &i in t.seats() {
            if runs[i].as_ref().unwrap().done() {
                finish(shop, runs, &mut duo, i)?;
            }
            if let Some(r) = &runs[i] {
                rotation.push(i, r.gen_.as_ref().unwrap().phase());
            }
        }
    }
}

pub(super) fn serve(
    shop: &mut Shop<'_, '_, '_>,
    rx: &Receiver<Command>,
    next: &mut Option<Command>,
    idle: Option<Duration>,
) -> Result<(), Failure> {
    let mut runs: Vec<_> = (0..shop.dec.seq_count()).map(|_| None).collect();
    let result = drive(shop, &mut runs, rx, next, idle);
    // Any ambiguous commit ends the entire load. Never continue from a
    // partially settled pair or reuse its command buffers for another job.
    if let Err(f) = &result {
        for r in runs.into_iter().flatten() {
            r.fail(f);
        }
    }
    result
}
