//! Isolated test only. Replay one complete GDN + MoE layer at a time.
//! No live request, no prefix reuse, no tuning choice in serving builds.
use super::*;
use std::cell::Cell;
use std::mem::swap;
mod score;
pub(in crate::decode::prefill) use score::capture;

thread_local! { static ACTIVE: Cell<bool> = const { Cell::new(false) }; }
pub(in crate::decode::prefill) fn selected(pos: u32) -> bool {
    matches!(pos, 0 | 245760 | 491520) && ACTIVE.get()
}

pub(super) fn campaign(_: &Gpu, mut d: Decoder, w: &model::Weights, ids: &[u32]) -> Result<()> {
    d.reset()?;
    assert_eq!(d.sweep.as_ref().unwrap().layout.pages, 280);
    let stage = d.set_pf_stage_extension(true, None)?.unwrap();
    assert_eq!(stage, (true, 25178));
    d.pf.as_mut().unwrap().stage_samples = None;
    println!("variant stage_slots={} mixer={}", stage.1, stage.0);
    ACTIVE.set(true);
    let mut rows = vec![0.; BATCH as usize * ple::WIDTH];
    for pos in (0..499999u32).step_by(BATCH as usize) {
        let n = (499999 - pos).min(BATCH);
        let tokens = &ids[pos as usize..(pos + n) as usize];
        rows.truncate(tokens.len() * ple::WIDTH);
        ple::prompt_into(w, &ids[..pos as usize], tokens, &mut rows);
        d.sweep_step(pos, n, 499999)?;
        assert!(d.sweeping());
        d.prefill(tokens, pos, &rows, true)?;
    }
    ACTIVE.set(false);
    d.sweep_finish()?;
    d.destroy();
    Ok(())
}

pub(in crate::decode::prefill::batch) fn run<'g>(
    d: &Decoder<'g>,
    pf: &mut Prefill,
    parts: &[Part],
    pos: u32,
) -> Result<()> {
    let base = pf.a;
    for (lo, hi) in [
        (0, 6),
        (6, 7),
        (7, 17),
        (17, 27),
        (27, 36),
        (36, 37),
        (37, 40),
    ] {
        pf.a = base;
        if hi == lo + 1 {
            compare(d, pf, parts, pos, lo)?;
        }
        // Always advance with the control, even on a rejected candidate.
        pf.a = base;
        let mut r = d.gpu.record(false)?;
        d.record_batch(&mut r, pf, &base, parts, pos, true, lo..hi);
        r.barrier_host();
        d.gpu.run(&r.finish()?)?;
    }
    pf.a = base;
    score::compare(d, pf, pos)
}

enum Change {
    Gate(Kernel, u32),
    Delta(Kernel, u32),
}
impl Change {
    fn switch(&mut self, pf: &mut Prefill) {
        match self {
            Self::Gate(kernel, rows) => {
                let k = pf.batch.as_mut().unwrap();
                swap(&mut k.gate_up, kernel);
                swap(&mut k.gate_rows, rows);
            }
            Self::Delta(kernel, groups) => {
                swap(&mut pf.delta.0, kernel);
                swap(&mut pf.delta.1, groups);
            }
        }
    }
    fn free(self, g: &Gpu) {
        let (Self::Gate(k, _) | Self::Delta(k, _)) = self;
        g.destroy_kernel(k);
    }
}

fn compare<'g>(
    d: &Decoder<'g>,
    pf: &mut Prefill,
    parts: &[Part],
    pos: u32,
    il: usize,
) -> Result<()> {
    assert!(matches!(d.layers[il].mixer, Mixer::Gdn(..)));
    let g = d.gpu;
    let base = pf.a;
    let states = &d.states.buffer;
    let bytes = base.wide.inj + u64::from(BATCH) * 16 - base.res;
    let len = bytes + states.size;
    assert!(len <= 512 << 20);
    let saved = g.buffer(Heap::Host, len)?;
    let transfer = |pf: &Prefill, host: &Buffer, save: bool| {
        g.once(|r| {
            r.barrier();
            for (src, offset, dst, size) in [
                (&pf.buf, base.res - pf.buf.addr, 0, bytes),
                (states, 0, bytes, states.size),
            ] {
                if save {
                    r.copy(src, offset, host, dst, size);
                } else {
                    r.copy(host, dst, src, offset, size);
                }
            }
            r.barrier();
            if save {
                r.barrier_host();
            }
        })
    };
    // Reuse two private coherent allocations across the entire experiment.
    // Including the starting image, at most 1.5 GiB of the 2 GiB allowance.
    let mut reference = g.buffer(Heap::Host, len)?;
    let mut actual = g.buffer(Heap::Host, len)?;
    transfer(pf, &saved, true)?;
    let record = |pf: &mut Prefill| {
        pf.a = base;
        let mut r = g.record_span()?;
        d.record_batch(&mut r, pf, &base, parts, pos, true, il..il + 1);
        r.barrier_host();
        r.finish()
    };
    let control = record(pf)?;
    g.run(&control)?;
    transfer(pf, &reference, true)?;
    println!("layer_fixture pos={pos} layer={il} bytes={len}");
    for (name, wg) in [("gate", 128), ("gate", 64), ("delta", 64), ("delta", 256)] {
        let mut variant = if name == "gate" {
            Change::Gate(
                g.kernel(
                    "gemm_expgu_iq4_xs",
                    kernels::XP_GEMM_EXPGU_IQ4_XS,
                    32,
                    &[wg, 1],
                )?,
                wg / 4,
            )
        } else {
            Change::Delta(
                g.kernel("pf_gdn_delta", kernels::XP_PF_GDN_DELTA, 32, &[wg])?,
                512 / wg,
            )
        };
        variant.switch(pf);
        let candidate = record(pf)?;
        variant.switch(pf);
        let mut equal = true;
        for rep in 0..9 {
            let mut times = [0.; 2];
            for index in [rep % 2, 1 - rep % 2] {
                transfer(pf, &saved, false)?;
                let cmd = if index == 0 { &control } else { &candidate };
                times[index] = g.run(cmd)?.unwrap().total_us;
                if rep == 0 || rep == 8 {
                    transfer(pf, &actual, true)?;
                    // SAFETY: both copies and their host barriers have fenced.
                    // Neither private mapping is used again until these borrows end.
                    let (a, b) = unsafe { (reference.bytes_mut(), actual.bytes_mut()) };
                    if a != b {
                        let offset = a.iter().zip(b).position(|(a, b)| a != b).unwrap();
                        assert_ne!(index, 0, "control drift at {offset}");
                        println!(
                            "rejected pos={pos} layer={il} kind={name} wg={wg} first_byte={offset}"
                        );
                        equal = false;
                        break;
                    }
                }
            }
            if !equal {
                break;
            }
            if rep >= 2 {
                println!(
                    "layer_time pos={pos} layer={il} kind={name} wg={wg} rep={rep} a={} b={}",
                    times[0], times[1]
                );
            }
        }
        drop(candidate);
        variant.free(g);
    }
    transfer(pf, &saved, false)?;
    g.free(reference);
    g.free(actual);
    g.free(saved);
    Ok(())
}
