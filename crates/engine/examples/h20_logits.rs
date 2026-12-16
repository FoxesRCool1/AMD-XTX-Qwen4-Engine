//! Standalone hardware diagnostic. One decoder, full-vocabulary comparisons
//! at the same positions. No service, prompts, sampled text or logits logged.
use engine::decode::{Decoder, seq_room};
use engine::sample::SampleParams;
use engine::spec::{Depth, Gen, Hooks, Phase, Session, Settings};
use model::Weights;

const STEPS: usize = 8;

fn start<'a>(
    w: &'a Weights,
    dec: &mut Decoder,
    session: &mut Session,
    ids: &'a [u32],
    cut: usize,
    private: bool,
) -> gpu::Result<Gen<'a>> {
    if !private {
        session.clear();
        if cut > 0 {
            session.side_boundary(cut);
        }
    }
    let cfg = Settings {
        n: STEPS,
        depth: Depth::Off,
        params: SampleParams::greedy(),
        eog: &[],
        first_logits: false,
        prompt_window: true,
        prefill: true,
        ckpt_every: if private { 0 } else { 1024 },
        ckpt_gen: 0,
        park: 0,
        cancel: None,
        round_log: false,
        suffix: None,
        images: &[],
    };
    let mut g = Gen::start(w, dec, session, ids, cfg)?;
    while g.phase() == Phase::Prompt {
        g.prompt_step(dec, session, if private { 256 } else { usize::MAX })?;
    }
    Ok(g)
}

#[derive(Default)]
struct Trace {
    logits: Vec<Vec<f32>>,
    tokens: Vec<u32>,
}

impl Trace {
    fn step(&mut self, g: &mut Gen, dec: &mut Decoder) -> gpu::Result<()> {
        g.round(dec, &mut Hooks::default())?;
        assert_eq!(g.produced(), self.logits.len() + 1);
        let scores = dec.logits()?;
        assert!(!scores.is_empty() && scores.iter().all(|v| v.is_finite()));
        self.logits.push(scores);
        Ok(())
    }

    fn reference(
        w: &Weights,
        dec: &mut Decoder,
        s: &mut Session,
        ids: &[u32],
        at: usize,
    ) -> gpu::Result<Self> {
        let mut g = start(w, dec, s, ids, at, false)?;
        let mut trace = Self::default();
        for _ in 0..STEPS {
            trace.step(&mut g, dec)?;
        }
        let generated = g.finish(s);
        assert_eq!(generated.stats.reused, 0);
        trace.tokens = generated.tokens;
        Ok(trace)
    }

    fn compare(&self, other: &Self, at: usize, name: &str) -> f32 {
        assert_eq!(self.tokens.len(), STEPS);
        assert_eq!(other.tokens.len(), STEPS);
        let mut peak = 0f32;
        let mut checked = 0;
        for i in 0..STEPS {
            let a = &self.logits[i];
            let b = &other.logits[i];
            assert_eq!(a.len(), b.len());
            for (x, y) in a.iter().zip(b) {
                peak = peak.max((x - y).abs());
            }
            checked += 1;
            // After a mismatch the next two prefixes would be different.
            if self.tokens[i] != other.tokens[i] {
                break;
            }
        }
        let equal = self.tokens == other.tokens;
        println!(
            r#"{{"fork":{at},"case":"{name}","steps":{checked},"max_abs":{peak},"tokens_equal":{equal}}}"#
        );
        if equal { peak } else { f32::INFINITY }
    }
}

fn check(w: &Weights, d: &mut Decoder, s: &mut Session, at: usize) -> gpu::Result<bool> {
    let prefix: Vec<_> = (0..at).map(|p| (p % 313 + 90) as u32).collect();
    let main = [prefix.as_slice(), &[30; 9]].concat();
    let side = [prefix.as_slice(), &[44; 30]].concat();
    let reference = Trace::reference(w, d, s, &side, at)?;
    let repeat = Trace::reference(w, d, s, &side, at)?;
    // Predeclared rule: no slack beyond independent run-to-run variation.
    // A changed greedy token in the controls invalidates the experiment.
    let tolerance = reference.compare(&repeat, at, "reference_repeat");
    assert!(tolerance.is_finite());
    let contiguous = Trace::reference(w, d, s, &side, 0)?;
    reference.compare(&contiguous, at, "different_chunking");
    let solo = Trace::reference(w, d, s, &main, at)?;
    let mut ok = true;
    for main_first in [true, false] {
        let mut g = start(w, d, s, &main, at, false)?;
        let mut live = Trace::default();
        if main_first {
            live.step(&mut g, d)?;
        }
        g.book(s);
        let mut branch = s.side_start(d, &side, STEPS, 2048).expect("side start");
        assert_eq!(branch.fork as usize, at);
        assert!(branch.lease.reserve(d, (side.len() + STEPS) as u32)?);
        branch.lease.enter(d, branch.end, 0)?;
        let mut f = start(w, d, &mut branch.private, &side, at, true)?;
        let mut private = Trace::default();
        for i in 0..STEPS {
            private.step(&mut f, d)?;
            if i + 1 < STEPS {
                branch.lease.leave(d, f.end())?;
                live.step(&mut g, d)?;
                branch
                    .lease
                    .enter(d, g.end().unwrap(), branch.lease.pages())?;
            }
        }
        let r = f.finish(&mut branch.private);
        assert_eq!(r.stats.reused, at);
        private.tokens = r.tokens;
        branch.lease.release(d)?;
        if !main_first {
            live.step(&mut g, d)?;
        }
        live.tokens = g.finish(s).tokens;
        let a = reference.compare(&private, at, if main_first { "side" } else { "side_first" });
        let b = solo.compare(
            &live,
            at,
            if main_first {
                "main"
            } else {
                "main_after_side"
            },
        );
        ok &= a <= tolerance && b <= tolerance;
    }
    Ok(ok)
}

// Make one real page request require all remaining device memory to
// stay free. This tests the real budget refusal without exhausting VRAM.
fn pressure(
    w: &Weights,
    gpu: &gpu::Gpu,
    d: &mut Decoder,
    s: &mut Session,
    capped: bool,
) -> gpu::Result<bool> {
    let at = 4096;
    let prefix: Vec<_> = (0..at).map(|p| (p % 313 + 90) as u32).collect();
    let main = [prefix.as_slice(), &[30; 9]].concat();
    let side = [prefix.as_slice(), &[44; 30]].concat();
    let solo = Trace::reference(w, d, s, &main, at)?;
    let mut g = start(w, d, s, &main, at, false)?;
    let mut live = Trace::default();
    live.step(&mut g, d)?;
    g.book(s);
    let heap = gpu::Heap::Device;
    let before = gpu.held(heap);
    let mut branch = s.side_start(d, &side, STEPS, 2048).expect("pressure fork");
    assert_eq!(branch.fork as usize, at);
    let mut failure = None;
    let mut keep_free = 0;
    let mut private = None;
    let mut trace = Trace::default();
    for i in 0..=3 {
        let pages = branch.lease.pages();
        let end = branch.fork + 512 + 256 * i;
        let reservation = if capped && i == 3 {
            keep_free = gpu.budget(heap)?.free();
            branch.lease.reserve_with_headroom(d, end, keep_free)
        } else {
            branch.lease.reserve(d, end)
        };
        match reservation {
            Err(gpu::Error::OutOfBudget { .. }) => {
                failure = Some(i);
                break;
            }
            Err(other) => return Err(other),
            Ok(fit) => assert!(fit),
        }
        assert_eq!(branch.lease.pages(), 2 + i as usize);
        branch.lease.enter(d, g.end().unwrap(), pages)?;
        if private.is_none() {
            private = Some(start(w, d, &mut branch.private, &side, at, true)?);
        }
        let f = private.as_mut().unwrap();
        trace.step(f, d)?;
        branch.lease.leave(d, f.end())?;
        live.step(&mut g, d)?;
    }
    drop(private);
    let pages = branch.lease.pages();
    branch.lease.release(d)?;
    let after = gpu.held(heap);
    let restored = before.bytes == after.bytes && before.buffers == after.buffers;
    while live.logits.len() < STEPS {
        live.step(&mut g, d)?;
    }
    live.tokens = g.finish(s).tokens;
    let exact = solo.compare(&live, at, "after_growth") == 0.;
    let refused = failure.unwrap_or(0);
    let ok = restored
        && exact
        && if capped {
            failure == Some(3)
        } else {
            failure.is_none()
        };
    println!(
        r#"{{"case":"pressure","capped":{capped},"keep_free":{keep_free},"failed_extension":{refused},"released_pages":{pages},"restored":{restored},"exact":{exact},"ok":{ok}}}"#
    );
    Ok(ok)
}

fn main() -> gpu::Result<()> {
    let stress = std::env::args().nth(1).as_deref() == Some("--pressure");
    let cuts: Vec<usize> = std::env::args()
        .skip(if stress { 2 } else { 1 })
        .map(|arg| arg.parse().unwrap())
        .collect();
    assert!(
        (stress || !cuts.is_empty()) && cuts.iter().all(|&n| (256..=131072).contains(&n)),
        "pass one or more fork positions in 256..=131072"
    );
    let w = Weights::open(gguf::locate::model_path()).unwrap();
    let gpu = gpu::Gpu::new()?;
    let (dw, _) = engine::weights::load(&gpu, &w.model, 1 << 30)?;
    let (ctx, hot) = seq_room(262144, true, 1);
    let mut d = Decoder::with_seqs(
        &gpu,
        &dw,
        ctx,
        w.cfg.rms_eps,
        w.cfg.rope_freq_base as f32,
        false,
        true,
        hot,
        false,
        1,
    )?;
    let mut s = Session::for_decoder(&d);
    let mut ok = true;
    if stress {
        for capped in [false, true] {
            ok &= pressure(&w, &gpu, &mut d, &mut s, capped)?;
        }
    }
    for at in cuts {
        ok &= check(&w, &mut d, &mut s, at)?;
    }
    s.destroy(&mut d);
    d.destroy();
    dw.free(&gpu);
    assert!(ok, "H20 branch parity failed");
    Ok(())
}
