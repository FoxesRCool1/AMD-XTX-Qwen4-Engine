//! One transient text stream on the same worker. No scheduler recursion,
//! permanent seat, shared sampler, tool dispatcher or checkpoint publication.
use super::*;
use crate::worker::Job;
use engine::spec::{Gen, SideError, SideStart};

fn quantum(key: &str, values: [usize; 3]) -> usize {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v| values.contains(v))
        .unwrap_or(values[1])
}

// Plain Side has no speculative or suffix columns. Even the final
// no-output poll of Gen::round must fit the admitted token range.
// Main's independent draft and prefill guard can extend past that range.
fn boundary(through: u32, side_end: u32, main_guard: u32, ctx: u32) -> u32 {
    through.min(side_end).max(main_guard).min(ctx)
}

#[test]
fn final_side_slice_does_not_reserve_an_extra_page() {
    for rounds in [1, 4, 8] {
        for size in [512, 768, 2048, 4095, 4096] {
            let end = 4088 + size;
            assert_eq!(boundary(end - 1 + rounds, end, 4200, 262144), end);
            assert_eq!(boundary(end + rounds, end, end + 10, 262144), end + 10);
            assert_eq!(boundary(end + rounds, end, end + 10, end + 1), end + 1);
        }
    }
}

pub(super) fn serve<'w>(
    shop: &mut Shop<'w, '_, '_>,
    job: Job,
    limit: usize,
    mut main: Option<&mut Run<'w>>,
) -> Result<(), Failure> {
    let mut at_prefill = false;
    if let Some(g) = main.as_ref().and_then(|r| r.gen_.as_ref()) {
        at_prefill = g.phase() == Phase::Prompt;
        g.book(shop.sess);
    }
    // side_start already allocates the two recurrent images.
    let before = shop.g.held(gpu::Heap::Device);
    let SideStart {
        mut lease,
        mut private,
        mut end,
        fork,
    } = match shop
        .sess
        .side_start(shop.dec, &job.req.prompt, job.req.max_tokens, limit)
    {
        Ok(s) => s,
        Err(reason) => {
            job.sink.finish(Err(match reason {
                SideError::NoCheckpoint(msg) => Failure::SideCheckpoint(msg),
                SideError::Refused(msg) => Failure::Unavailable(msg),
            }));
            return Ok(());
        }
    };
    let main_start = end.0;
    let mut device_high = shop.g.held(gpu::Heap::Device).bytes;
    let mut generated = None;
    let chunk = quantum("AMD_H20_CHUNK", [128, 256, 512]);
    let rounds = quantum("AMD_H20_ROUNDS", [1, 4, 8]);
    let prompt = job.req.prompt.len() as u32;
    let side_end = prompt + job.req.max_tokens as u32;
    let mut side: Option<Box<Run>> = None;
    let mut pending = Some(job);
    let mut turns = 0;
    let mut pos = fork;
    let mut duo = Duo::default();
    let mut active = false;
    let result = (|| -> Result<(), Failure> {
        loop {
            let pages = lease.pages();
            let through = if pos < prompt - 1 {
                let end = pos + chunk as u32;
                if prompt.saturating_sub(end) <= 9 {
                    prompt
                } else {
                    end
                }
            } else {
                pos + rounds as u32
            };
            // Leave room for one main quantum and rejected draft columns.
            let tail = if main
                .as_ref()
                .and_then(|r| r.gen_.as_ref())
                .is_some_and(|g| g.phase() == Phase::Prompt)
            {
                Gen::SIDE_TAIL_MAX
            } else {
                0
            };
            let boundary = boundary(
                through,
                side_end,
                end.0 + tail + 4 * rounds as u32 + 8,
                shop.dec.ctx,
            );
            if active && !lease.covers(boundary) {
                lease.leave(shop.dec, Some((pos, None))).map_err(failure)?;
                std::mem::swap(shop.sess, &mut private);
                active = false;
            }
            if !active {
                match lease.reserve(shop.dec, boundary) {
                    Ok(true) => {}
                    Ok(false) => {
                        return Err(Failure::Unavailable("side cancelled at ring guard".into()));
                    }
                    Err(e) => {
                        return Err(Failure::Unavailable(format!(
                            "side allocation refused: {e}"
                        )));
                    }
                }
                device_high = device_high.max(shop.g.held(gpu::Heap::Device).bytes);
                lease.enter(shop.dec, end, pages).map_err(failure)?;
                std::mem::swap(shop.sess, &mut private);
                active = true;
            }
            if let Some(job) = pending.take() {
                side = Some(match Run::start(shop, job, None) {
                    Start::Run(r) => r,
                    Start::Refused => return Ok(()),
                    Start::Fatal(f) => return Err(f),
                });
            }
            let run = side.as_mut().unwrap();
            run.with(|g, h, _| {
                if g.phase() == Phase::Prompt {
                    g.prompt_step(shop.dec, shop.sess, chunk)?;
                    // Finish the short generation header in this slice.
                    // Each quiet step would otherwise swap both state
                    // images just to process one delimiter.
                    while g.phase() == Phase::Prompt && prompt - g.end().unwrap().0 <= 9 {
                        g.prompt_step(shop.dec, shop.sess, chunk)?;
                    }
                } else {
                    for _ in 0..rounds {
                        g.round(shop.dec, h)?;
                        if g.phase() == Phase::Done {
                            break;
                        }
                    }
                }
                Ok(())
            })
            .map_err(failure)?;
            turns += 1;
            if run.done() {
                // No budget continuation or native snapshot is legal for
                // this request. Only acknowledge after the main restore.
                let done = run.gen_.take().unwrap();
                generated = Some(
                    duo.finish(shop.dec, shop.sess, done, None)
                        .map_err(failure)?,
                );
                break;
            }
            let next = run.gen_.as_ref().unwrap().end().unwrap();
            pos = next.0;
            if main.as_ref().is_none_or(|r| r.done()) {
                continue;
            }
            lease.leave(shop.dec, Some(next)).map_err(failure)?;
            std::mem::swap(shop.sess, &mut private);
            active = false;
            if let Some(r) = main.as_deref_mut().filter(|r| !r.done()) {
                r.with(|g, h, _| {
                    for _ in 0..rounds {
                        if g.phase() == Phase::Prompt {
                            g.prompt_step(shop.dec, shop.sess, chunk)?;
                        } else {
                            g.round(shop.dec, h)?;
                        }
                        if g.phase() == Phase::Done {
                            break;
                        }
                    }
                    Ok(())
                })
                .map_err(failure)?;
                end = r
                    .gen_
                    .as_ref()
                    .unwrap()
                    .end()
                    .ok_or_else(|| Failure::Unavailable("main prefill cancelled".into()))?;
            }
        }
        Ok(())
    })();
    if active {
        std::mem::swap(shop.sess, &mut private);
    }
    let bytes = lease.bytes();
    let pages = lease.pages();
    let result = match lease.release(shop.dec) {
        Ok(copied) => {
            let held = shop.g.held(gpu::Heap::Device);
            let after = held.bytes;
            let cancelled = generated.as_ref().is_some_and(|g| g.cancelled);
            eprintln!(
                "h20: fork={fork} slices={turns} private_bytes={bytes} copied_bytes={copied} main_end={} device_after={after} device_before={} buffers_before={} buffers_after={} device_high={device_high} released_pages={pages} cancelled={cancelled}",
                end.0, before.bytes, before.buffers, held.buffers
            );
            if let (Some(run), Some(g)) = (side.as_mut(), generated) {
                run.h20 = Some(serde_json::json!({"fork":fork,"slices":turns,"chunk":chunk,
                    "rounds":rounds,"pages":pages,"private_bytes":bytes,"copied_bytes":copied,
                    "main_start":main_start,"main_end":end.0,"main_prefill":at_prefill,
                    "device_high":device_high,"device_after":after}));
                run.report(shop, g, false);
            }
            result
        }
        Err(e) => Err(failure(e)),
    };
    if let Err(e) = &result {
        if let Some(job) = pending {
            job.sink.finish(Err(e.clone()));
        }
        if let Some(run) = side {
            run.fail(e);
        }
    }
    match result {
        Err(Failure::Unavailable(_)) => Ok(()),
        r => r,
    }
}
