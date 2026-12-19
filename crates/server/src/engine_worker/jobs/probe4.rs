//! Quiet, exclusive jobs only. A refusal cannot trigger a cold generation.
use super::*;
use crate::api::probe4::Job;
use engine::sample::SampleParams;
use engine::spec::{Depth, Gen, Settings};

pub(super) fn serve(shop: &mut Shop, job: Box<Job>) -> Result<(), Failure> {
    let cfg = Settings {
        n: 1,
        depth: Depth::Off,
        params: SampleParams::greedy(),
        eog: &[],
        first_logits: false,
        prompt_window: true,
        prefill: true,
        ckpt_every: 0,
        ckpt_gen: 0,
        park: 0,
        cancel: None,
        round_log: false,
        suffix: None,
        images: &[],
    };
    let prompts = job.prompts.each_ref().map(Vec::as_slice);
    let common = prompts
        .iter()
        .map(|p| p.len())
        .min()
        .unwrap()
        .saturating_sub(1);
    let split = (0..common)
        .find(|&at| prompts.iter().any(|p| p[at] != prompts[0][at]))
        .unwrap_or(common);
    let mut run = || {
        job.check()?;
        let (pairs, trace) = shop.sess.private_group(
            shop.dec,
            &prompts,
            split,
            0,
            |d, child, p| {
                let mut g = Gen::start(shop.w, d, child, p, cfg)?;
                while g.phase() == Phase::Prompt {
                    job.check()?;
                    g.prompt_step(d, child, 128)?;
                }
                job.check()
            },
            |d, child, p, _| {
                job.check()?;
                let mut g = Gen::start(shop.w, d, child, p, cfg)?;
                while g.phase() == Phase::Prompt {
                    job.check()?;
                    g.prompt_step(d, child, 128)?;
                }
                job.check()?;
                g.raw_pair(d, job.labels, false)
            },
        )?;
        job.check()?;
        Ok(job.result(pairs.try_into().expect("four branches"), trace))
    };
    match run() {
        Ok(value) => job.finish(Ok(value)),
        Err(gpu::Error::Cancelled | gpu::Error::Missing(_) | gpu::Error::OutOfBudget { .. }) => {
            job.finish(Err(Failure::Unavailable("private scores refused".into())))
        }
        Err(e) => {
            let f = failure(e);
            job.finish(Err(f.clone()));
            return Err(f);
        }
    }
    Ok(())
}
