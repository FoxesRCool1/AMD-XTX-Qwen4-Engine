//! One job on the engine thread: its generation (two of them when the thinking budget closes the
//! think block), its stream, its statistics.

mod progress;
mod report;
use super::{Options, failure, held::Held, marks::header_marks, request::gen_stats, snapshot};
use crate::budget::Track;
use crate::rounds::write_rounds;
use crate::tower::{self, Rows, Tower};
use crate::worker::{Failure, GenRequest, Job, SessionTimes, Sink};
use engine::decode::Decoder;
use engine::sample::{Mt19937, SampleParams};
use engine::spec::{self, Duo, Gen, Generated, Hooks, ImageCells, Phase, Session, Settings};
use gpu::Gpu;
use progress::Prefill;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

/// What the jobs of one load share.
pub(super) struct Shop<'w, 'g, 'd> {
    pub(super) g: &'g Gpu,
    pub(super) w: &'w model::Weights,
    pub(super) eog: &'w [u32],
    pub(super) park: usize,
    pub(super) opt: &'w Options,
    pub(super) dec: &'d mut Decoder<'g>,
    pub(super) sess: &'d mut Session,
    pub(super) tower: &'d mut Option<Tower>,
    pub(super) round_log: &'d mut Option<std::io::BufWriter<std::fs::File>>,
    /// Seconds of the load, for the first job that reports.
    pub(super) load_s: f64,
    /// The slot cache's promotion counters after the last request (TODO DC2).
    pub(super) promoted_last: [u64; 2],
}

/// What a job's generation borrows.
struct Inputs {
    req: GenRequest,
    cancel: Arc<AtomicBool>,
    rows: Vec<Rows>,
}

/// A job that is being served. (The generation is declared before what it borrows.)
pub(super) struct Run<'w> {
    pub(super) h20: Option<serde_json::Value>,
    checkpoint: Option<serde_json::Value>,
    pub(super) swarm_pair: Option<crate::worker::SwarmPair>,
    pub(super) sibling_rounds: usize,
    pub(super) gen_: Option<Gen<'w>>,
    cells: Held<Vec<ImageCells<'w>>>,
    /// The prompt of the second generation: the first one's, the thinking, the forced close.
    second: Option<Held<Vec<u32>>>,
    inputs: Held<Inputs>,
    sink: Option<Box<dyn Sink>>,
    prefill: Option<Prefill>,
    rng: Mt19937,
    seed: u32,
    params: SampleParams,
    /// Checkpoint and parking settings of its session.
    keep: (usize, usize, usize),
    /// `cache_prompt: false`: its own session, and what parking the live sequence took.
    pub(super) cold: Option<Session>,
    cold_park: Option<Box<spec::Stats>>,
    track: Option<Track>,
    think: Vec<u32>,
    sink_stopped: bool,
    /// The first generation's result while the second runs.
    first: Option<Generated>,
    t_req: Instant,
    queue_s: f64,
    image: (usize, f64),
    tier0: engine::decode::trace::Acc,
}

/// How [`Run::start`] went.
pub(super) enum Start<'w> {
    Run(Box<Run<'w>>),
    /// The job was answered with an error that is its own.
    Refused,
    /// The engine cannot go on.
    Fatal(Failure),
}

impl Start<'_> {
    fn refused(sink: Box<dyn Sink>, reason: String) -> Self {
        sink.finish(Err(Failure::Unavailable(reason)));
        Self::Refused
    }

    /// The job hasn't joined the running set yet, so answer it here before teardown.
    fn fatal(sink: Box<dyn Sink>, f: Failure) -> Self {
        sink.finish(Err(f.clone()));
        Self::Fatal(f)
    }
}

/// A job that neither shares the card nor has one start beside it: it resets the decoder
/// (`cache_prompt: false`) or brings images (the tower works in the prefill scratch).
pub(super) fn exclusive(req: &GenRequest) -> bool {
    !req.cache_prompt || !req.images.is_empty()
}

impl<'w> Run<'w> {
    pub(super) fn exclusive(&self) -> bool {
        // SAFETY: `self.inputs` is alive
        exclusive(&unsafe { self.inputs.get() }.req)
    }

    /// Takes `job` up: `beside` = the generation that is running, if one is.
    pub(super) fn start(
        shop: &mut Shop<'w, '_, '_>,
        job: Job,
        beside: Option<&Gen<'_>>,
    ) -> Start<'w> {
        let Job {
            req,
            sink,
            cancel,
            queued,
        } = job;
        let seed = req.seed.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos() ^ d.as_secs() as u32)
        });
        let t_req = Instant::now();
        // the wait behind other jobs; the first job of a lazy load waited for the load instead
        let queue_s = (t_req.duration_since(queued).as_secs_f64() - shop.load_s).max(0.0);
        // A cold request takes over the decoder. Older parked conversations
        // still own their host buffers and can be resumed by later requests.
        let (mut cold, mut cold_park) = (None, None);
        let mut keep = (spec::Config::CKPT_EVERY, spec::Config::CKPT_GEN, shop.park);
        if req.side().is_some() {
            keep = (0, 0, 0);
        } else if !req.cache_prompt {
            let mut stats = Box::<spec::Stats>::default();
            if let Err(e) = shop
                .sess
                .park_live_with_stats(shop.dec, shop.park, &mut stats)
            {
                return Start::fatal(sink, Failure::Internal(format!("parking: {e}")));
            }
            cold_park = Some(stats);
            shop.sess.clear();
            // a cold session: no checkpoints, no parking
            (cold, keep) = (Some(Session::default()), (0, 0, 0));
        }
        // images: embeddings from the tower (or its cache) before the prompt is fed
        let (rows, encoded, image_s) = match (shop.tower.as_mut(), req.images.is_empty()) {
            (_, true) => (Vec::new(), 0, 0.0),
            (Some(t), false) => match t.rows(shop.g, shop.dec, &req.images, req.cache_prompt) {
                Ok(r) => r,
                Err(Failure::Unavailable(reason)) => return Start::refused(sink, reason),
                Err(e) => return Start::fatal(sink, e),
            },
            (None, false) => {
                return Start::refused(sink, "the engine runs without a vision tower".into());
            }
        };
        let params = SampleParams {
            temp: req.sampling.temp,
            top_k: req.sampling.top_k,
            top_p: req.sampling.top_p,
            min_p: req.sampling.min_p,
            repeat: req.sampling.repeat,
            freq: req.sampling.freq,
            present: req.sampling.present,
            n_hist: req.sampling.last_n.min(engine::sample::MAX_HIST as u32),
            ..SampleParams::bench()
        };
        let track = req.think_budget.clone().map(Track::new);
        let n = req.max_tokens;
        let checkpoint = match snapshot::restore(shop, &req) {
            Ok(status) => status,
            Err(e) => return Start::fatal(sink, failure(e)),
        };
        let inputs = Held::new(Inputs { req, cancel, rows });
        // SAFETY: `inputs` goes into the `Run` below, behind everything that borrows from it
        let inp: &'w Inputs = unsafe { inputs.get() };
        let mut run = Box::new(Run {
            h20: None,
            checkpoint,
            swarm_pair: inp.req.swarm_pair.as_deref().copied(),
            sibling_rounds: 0,
            gen_: None,
            cells: Held::new(tower::cells(&inp.req.images, &inp.rows)),
            second: None,
            inputs,
            sink: Some(sink),
            prefill: None,
            rng: Mt19937::new(seed),
            seed,
            params,
            keep,
            cold,
            cold_park,
            track,
            think: Vec::new(),
            sink_stopped: false,
            first: None,
            t_req,
            queue_s,
            image: (encoded, image_s),
            tier0: shop.dec.tier_acc(),
        });
        match run.begin(shop, &inp.req.prompt, n, beside) {
            Ok(()) => Start::Run(run),
            Err(e) => Start::fatal(run.sink.take().unwrap(), failure(e)),
        }
    }

    /// Starts a generation of up to `n` tokens on `prompt`.
    fn begin(
        &mut self,
        shop: &mut Shop<'w, '_, '_>,
        prompt: &'w [u32],
        n: usize,
        beside: Option<&Gen<'_>>,
    ) -> gpu::Result<()> {
        let opt = shop.opt;
        // SAFETY: both are fields of `self`, declared behind the generation
        let (inp, cells): (&'w Inputs, &'w Vec<ImageCells<'w>>) =
            unsafe { (self.inputs.get(), self.cells.get()) };
        let sess = self.cold.as_mut().unwrap_or(&mut *shop.sess);
        if self.first.is_some() {
            // the forced close of a spent thinking budget: the same request, not a new one
            sess.continue_swarm();
        } else {
            sess.set_swarm(inp.req.swarm.as_deref().cloned());
        }
        if let Some(t) = opt.turn_start {
            sess.set_headers(&header_marks(prompt, t, opt.system_role));
            if inp.req.scope.is_some() {
                // A cold replay must split at the same fork as the resident
                // prompt. Keep the final header split on both paths. Neither
                // cold nor private requests publish intermediate checkpoints.
                // Leave room for a short edit to the end of the user turn.
                // A fork too close to the header misses such rewrites and
                // forces a restore from a distant periodic checkpoint.
                const TAIL: usize = 32;
                let mut turns = prompt.iter().enumerate().rev().filter(|&(_, &id)| id == t);
                if let Some((at, _)) = turns.next() {
                    if !inp.req.cache_prompt
                        && let Some((prior, _)) = turns.next()
                    {
                        sess.side_boundary(prior.saturating_sub(TAIL));
                    }
                    sess.side_boundary(at.saturating_sub(TAIL));
                }
            }
        }
        if inp.req.match_prefill {
            sess.match_prefill();
        }
        let side = inp.req.side().is_some();
        let stops = self.sink.as_ref().unwrap().has_stop_strings();
        let wide = opt.auto_solo && shop.dec.verify_cols() == engine::decode::MAX_VERIFY_COLS;
        let cfg = Settings {
            n,
            depth: opt.request_depth(side, wide, stops),
            params: self.params,
            eog: shop.eog,
            first_logits: false,
            prompt_window: true,
            prefill: true,
            ckpt_every: self.keep.0,
            ckpt_gen: self.keep.1,
            park: self.keep.2,
            cancel: Some(&*inp.cancel),
            round_log: shop.round_log.is_some(),
            suffix: if side { None } else { opt.suffix },
            images: cells,
        };
        let mut generation = match beside {
            Some(o) => Gen::start_beside(shop.w, shop.dec, sess, o, prompt, cfg)?,
            None => Gen::start(shop.w, shop.dec, sess, prompt, cfg)?,
        };
        generation.configure_solo(wide, stops);
        if let Some(token) = inp.req.scope.as_ref().and_then(|s| s.tool_start) {
            generation.exclude_side_tool(token);
        }
        if self.first.is_none() {
            let sink = self.sink.as_deref_mut().unwrap();
            self.prefill = Some(Prefill::start(&generation, prompt.len(), sink));
        }
        self.gen_ = Some(generation);
        Ok(())
    }

    pub(super) fn done(&self) -> bool {
        self.gen_.as_ref().is_some_and(|g| g.phase() == Phase::Done)
    }

    /// Runs `f` with the generation, its hooks (the stream of this job, its random numbers) and
    /// its own session, if it has one.
    pub(super) fn with<R>(
        &mut self,
        f: impl FnOnce(&mut Gen<'w>, &mut Hooks<'_>, Option<&mut Session>) -> gpu::Result<R>,
    ) -> gpu::Result<R> {
        let Run {
            gen_,
            rng,
            sink,
            prefill,
            track,
            think,
            sink_stopped,
            first,
            cold,
            ..
        } = self;
        let sink = sink.as_deref_mut().unwrap();
        let thinking = first.is_none();
        let mut on = |t: &[u32]| {
            if let Some(p) = prefill.take() {
                p.finish(sink);
            }
            match track.as_mut().filter(|_| thinking) {
                Some(tr) => {
                    let (k, stop) = tr.step(t);
                    think.extend_from_slice(&t[..k]);
                    *sink_stopped = !sink.tokens(&t[..k]);
                    !*sink_stopped && !stop
                }
                None => sink.tokens(t),
            }
        };
        let mut h = Hooks {
            rng: Some(rng),
            tamper: None,
            on_tokens: Some(&mut on),
        };
        let g = gen_.as_mut().unwrap();
        let result = f(g, &mut h, cold.as_mut())?;
        if let Some(p) = prefill {
            p.advance(g, sink);
        }
        Ok(result)
    }

    /// The generation is over: `true` = the job is answered; `false` = its second generation has
    /// started (the thinking budget closed the think block). `other` = the generation of the job
    /// that still runs, if one does.
    pub(super) fn stage_done(
        &mut self,
        shop: &mut Shop<'w, '_, '_>,
        duo: &mut Duo,
        other: Option<&Gen<'_>>,
    ) -> gpu::Result<bool> {
        // SAFETY: `self.inputs` is alive
        let inp: &'w Inputs = unsafe { self.inputs.get() };
        let done = self.gen_.take().unwrap();
        let sess = self.cold.as_mut().unwrap_or(&mut *shop.sess);
        let mut g = duo.finish(shop.dec, sess, done, other)?;
        let cancelled = || inp.cancel.load(std::sync::atomic::Ordering::Relaxed);
        match (self.first.take(), self.track.as_ref()) {
            (Some(first), _) => g = crate::budget::merge(first, g),
            // the first generation of a budgeted request (see `budget::run`)
            (None, Some(tr)) if tr.spent => {
                let forced = &inp.req.think_budget.as_ref().unwrap().forced;
                g.tokens.truncate(self.think.len());
                let sent = self.think.len() + forced.len();
                if !self.sink_stopped && sent < inp.req.max_tokens && !cancelled() {
                    g.tokens.extend_from_slice(forced);
                    if self.sink.as_mut().unwrap().tokens(forced) {
                        let mut p = inp.req.prompt.clone();
                        p.extend_from_slice(&self.think);
                        p.extend_from_slice(forced);
                        let held = Held::new(p);
                        // SAFETY: `held` goes into `self.second`, declared behind the generation
                        let prompt: &'w [u32] = unsafe { held.get() };
                        self.second = Some(held);
                        self.first = Some(g);
                        self.begin(shop, prompt, inp.req.max_tokens - sent, other)?;
                        return Ok(false);
                    }
                }
            }
            _ => {}
        }
        if !cancelled() && !g.cancelled && !self.sink_stopped && self.second.is_none() {
            snapshot::save(shop, &inp.req, &mut self.checkpoint)?;
        }
        self.report(shop, g, other.is_some());
        Ok(true)
    }

    /// Answers the job with a failure of the engine.
    pub(super) fn fail(mut self: Box<Self>, f: &Failure) {
        if let Some(s) = self.sink.take() {
            s.finish(Err(f.clone()));
        }
    }
}
