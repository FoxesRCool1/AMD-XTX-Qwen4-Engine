//! A generation as a machine that is stepped from outside (TODO MA3): [`Gen::start`] finds where the
//! prompt starts, [`Gen::prompt_step`] decodes one chunk, window or step of it, [`Gen::round`] produces
//! the tokens of one round, [`Gen::finish`] books the sequence into the session. [`generate_in`] is the
//! loop over these — and a caller with two requests can step two of them in turn, or let them share
//! a window ([`Gen::round_begin`] … [`Gen::round_end`], `spec/pair.rs`).
//!
//! The machine holds what the loop's locals held; the decoder and the session are passed to every
//! call (two machines share them), and so are the caller's hooks ([`Hooks`]: the random stream, the
//! token callback), which are borrowed for the call only.

use super::*;
use std::sync::atomic::Ordering;

mod fork;
mod gather;
mod pair;
pub use pair::Duo;
#[cfg(test)]
mod replay;
mod round;
#[cfg(feature = "probe4")]
mod score;
mod settings;
mod solo;
pub use round::{Columns, Round};
pub use settings::{Hooks, Settings};
pub use solo::generate_in;

/// Where a generation stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    /// Prompt tokens are left to decode: [`Gen::prompt_step`].
    Prompt,
    /// The prompt is in; tokens are produced: [`Gen::round`].
    Rounds,
    /// Nothing more to do: [`Gen::finish`].
    Done,
}

/// One generation ([`generate_in`] as a machine).
pub struct Gen<'a> {
    w: &'a model::Weights,
    prompt: &'a [u32],
    cfg: Settings<'a>,
    plan: images::Plan<'a>,
    spec: bool,
    private_side: bool,
    side_tool: Option<u32>,
    np: usize,
    st: Stats,
    drafts_log: Vec<(u32, Vec<u32>)>,
    first_logits: Option<Vec<f32>>,
    t0: Instant,
    phase: Phase,
    /// The suffix index: built beside the prompt, joined when the prompt is in.
    index_job: Option<std::thread::JoinHandle<suffix::SuffixIndex>>,
    index: suffix::SuffixIndex,
    region: suffix::Region,
    keep: Vec<usize>,
    hdrs: Vec<usize>,
    ch: Chunks,
    match_prefill: bool,
    /// Prompt phase: the next position to decode, the last checkpoint, PLE rows gathered ahead.
    pos: usize,
    last_ck: usize,
    ahead: Option<(usize, usize, Vec<f32>)>,
    /// Alternate two prompt buffers. Release both before the first decode round.
    spare: Vec<f32>,
    /// Shared by quiet steps, plain steps and draft verification in this generation.
    window_ple: Vec<f32>,
    /// Rounds: every token with a known id; `seq[pos0]` is the next one the trunk decodes.
    seq: Vec<u32>,
    pos0: usize,
    eog: bool,
    cancelled: bool,
    /// The prompt was given up before it was in (the session keeps what was decoded).
    cut: bool,
    t_gen: Instant,
    tl: Timeline,
}

fn lap(t: &mut Instant) -> f64 {
    let now = Instant::now();
    let d = (now - *t).as_secs_f64();
    *t = now;
    d
}

impl<'a> Gen<'a> {
    /// Starts a generation on `prompt`: picks the resident sequence ([`Session`]), brings the decoder
    /// to the longest prefix it still holds, and stands before the first prompt token to decode.
    pub fn start(
        w: &'a model::Weights,
        dec: &mut Decoder,
        sess: &mut Session,
        prompt: &'a [u32],
        cfg: Settings<'a>,
    ) -> Result<Gen<'a>> {
        let t0 = Instant::now();
        assert!(!prompt.is_empty() && cfg.n > 0);
        cfg.depth.check();
        let cfg = cfg.for_device()?;
        assert!(cfg.params.n_hist as usize <= crate::sample::MAX_HIST);
        let spec = cfg.depth.drafts() > 0;
        let mut st = Stats::default();
        let np = prompt.len();
        let plan = images::Plan::new(prompt, cfg.images);
        let t = Instant::now();
        let next = std::mem::take(&mut sess.next);
        sess.advise(&mut st, dec);
        st.switched = sess.route(dec, plan.ident(prompt), spec, &mut st)?;
        st.seq = dec.seq_active();
        st.switch_s = t.elapsed().as_secs_f64();
        // TODO C2 / C3 / C7: request-local suffix index, built over the prompt beside the prompt's GPU work
        let index_job = cfg.suffix.map(|_| sess.index_for(prompt));
        let (start, ch, match_prefill) = begin(dec, sess, &mut st, prompt, &plan, &cfg, next)?;
        sess.start_lease(&mut st, dec, start);
        let (keep, hdrs) = sess.keep(np - 1, cfg.ckpt_every > 0 || match_prefill);
        let mut g = Gen {
            private_side: sess.private_side,
            side_tool: None,
            w,
            prompt,
            cfg,
            plan,
            spec,
            np,
            st,
            drafts_log: Vec::new(),
            first_logits: None,
            t0,
            phase: Phase::Prompt,
            index_job,
            index: Default::default(),
            region: suffix::Region::Answer,
            keep,
            hdrs,
            ch,
            match_prefill,
            pos: start,
            last_ck: start,
            ahead: None,
            spare: Vec::new(),
            window_ple: Vec::new(),
            seq: Vec::new(),
            pos0: np - 1,
            eog: false,
            cancelled: false,
            cut: false,
            t_gen: t0,
            tl: Timeline::default(),
        };
        if g.pos >= np - 1 {
            g.prompt_done(dec)?;
        }
        Ok(g)
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The resident sequence this generation runs on ([`Decoder::seq_active`] while it does).
    pub fn seq(&self) -> usize {
        self.st.seq
    }

    /// When the generation was started.
    pub fn started(&self) -> Instant {
        self.t0
    }

    /// Tokens produced so far.
    pub fn produced(&self) -> usize {
        self.seq.len().saturating_sub(self.np)
    }

    /// Whether speculation is on (the MTP cache is kept level with the sequence).
    pub fn spec(&self) -> bool {
        self.spec
    }

    fn gone(&self) -> bool {
        self.cfg.cancel.is_some_and(|c| c.load(Ordering::Relaxed))
    }

    /// Where the decoder's sequence stands for this generation: (length, the token at that position
    /// when the MTP cache is in use) — what [`Decoder::seq_switch`] and [`Decoder::checkpoint`] ask
    /// for. `None` once it is done.
    pub fn end(&self) -> Option<(u32, Option<u32>)> {
        match self.phase {
            Phase::Prompt => {
                let tok =
                    (self.spec && !self.plan.is_image(self.pos)).then(|| self.prompt[self.pos]);
                Some((self.pos as u32, tok))
            }
            Phase::Rounds => Some((self.pos0 as u32, self.spec.then(|| self.seq[self.pos0]))),
            // its rounds are over: where they left the sequence
            Phase::Done if !self.cut => {
                Some((self.pos0 as u32, self.spec.then(|| self.seq[self.pos0])))
            }
            Phase::Done => None,
        }
    }

    /// Writes into the session what the decoder holds of this generation right now, as
    /// [`Gen::finish`] will at its end: so that a second request, started while this one runs, finds
    /// the sequence (and can start from a prefix of it). Call it with the decoder on this
    /// generation's sequence.
    pub fn book(&self, sess: &mut Session) {
        match self.phase {
            Phase::Prompt => {
                sess.seq.clear();
                sess.seq.extend_from_slice(&self.prompt[..=self.pos]);
                self.plan.mark(&mut sess.seq);
                (sess.fed, sess.spec, sess.np) = (self.pos, self.spec, self.pos + 1);
            }
            Phase::Rounds => {
                sess.fed = self.pos0;
                sess.seq = self.seq.clone();
                self.plan.mark(&mut sess.seq);
                sess.spec = self.spec;
                sess.np = self.np;
            }
            Phase::Done => {}
        }
    }

    /// The prompt is in: its end checkpoint, the suffix index, the sequence for the rounds.
    fn prompt_done(&mut self, dec: &mut Decoder) -> Result<()> {
        self.spare = Vec::new();
        self.ahead = None;
        let (np, prompt) = (self.np, self.prompt);
        // The next request's history will differ from this sequence somewhere after the prompt: keep the
        // state of this point (unless the request resumed exactly here from a checkpoint).
        if !self.private_side && dec.checkpoint_at(np as u32 - 1) != Some(np as u32 - 1) {
            let tok = self.spec.then(|| prompt[np - 1]);
            checkpoint(dec, &mut self.st, np - 1, tok, &self.keep)?;
        }
        // committed tokens are fed before each proposal; the region starts where the prompt ends
        let t_join = Instant::now();
        self.index = (self.index_job.take()).map_or_else(Default::default, |h| h.join().unwrap());
        self.index.mark();
        self.st.pre_join_s = t_join.elapsed().as_secs_f64();
        self.region = self.cfg.suffix.map_or(suffix::Region::Answer, |p| {
            p.track(suffix::Region::Answer, prompt)
        });
        self.st.prompt_s = self.t0.elapsed().as_secs_f64();
        // seq = every token with a known id; seq[pos0] = id_last is the next one the trunk decodes
        self.seq = prompt.to_vec();
        self.pos0 = np - 1;
        self.t_gen = Instant::now();
        self.last_ck = np - 1;
        self.phase = Phase::Rounds;
        Ok(())
    }

    /// Decodes the next part of the prompt: a prefill chunk, a quiet window or a quiet step (with the
    /// checkpoint that is due behind it). A cancelled request stops here: the session keeps what was
    /// decoded. `cap` bounds a prefill chunk (cells; `usize::MAX` = the chunk plan's own size) — for
    /// a caller that has another generation waiting for the card.
    ///
    /// No prediction is read from a prompt token but the last: no LM head, no sampler. Whole groups of
    /// MAX_COLS tokens go through one quiet window (TODO 7.1: every weight read once per group, columns
    /// bit-identical to steps); the rest, and always the last of them, through quiet steps, which leave
    /// the state committed and the MTP cache level with the sequence for the checkpoint below.
    pub fn prompt_step(&mut self, dec: &mut Decoder, sess: &mut Session, cap: usize) -> Result<()> {
        assert_eq!(self.phase, Phase::Prompt);
        let (np, prompt, spec, cfg) = (self.np, self.prompt, self.spec, self.cfg);
        let pos = self.pos;
        if self.gone() {
            // The decoder stands at pos; the next token is kept too (catch-up when parking).
            let ready = dec.prefill_ready(pos as u32);
            self.plan.keep(sess, prompt, pos, spec, ready);
            self.st.prompt_s = self.t0.elapsed().as_secs_f64();
            (self.cancelled, self.cut, self.phase) = (true, true, Phase::Done);
            return Ok(());
        }
        let left = np - 1 - pos;
        let chunk = self.prompt_chunk(pos, cap);
        let fits = cfg.prefill && dec.prefill_fits(pos as u32, chunk as u32);
        let (rows, want_chunk) = self.plan.chunk(pos, chunk, fits, self.ch.min(pos, chunk));
        if want_chunk && (!spec || dec.prefill_ready(pos as u32)) {
            self.ch.served(pos, chunk);
            let ples = match self.ahead.take() {
                Some((p, n, v)) if p == pos && n == chunk => v,
                stale => gather::prompt(
                    self.w,
                    prompt,
                    pos,
                    chunk,
                    stale.map(|(_, _, v)| v).unwrap_or_default(),
                ),
            };
            let next = (pos + chunk, self.prompt_chunk(pos + chunk, cap));
            let w = self.w;
            let spare = std::mem::take(&mut self.spare);
            let (r, v) = std::thread::scope(|s| {
                let h = (next.1 >= chunk_min())
                    .then(|| s.spawn(move || gather::prompt(w, prompt, next.0, next.1, spare)));
                let r =
                    dec.prefill_cells(&prompt[pos..pos + chunk], pos as u32, &ples, spec, &rows);
                (r, h.map(|h| h.join().unwrap()))
            });
            r?;
            if let Some(v) = v {
                self.spare = ples;
                self.ahead = Some((next.0, next.1, v));
            }
            self.pos += chunk;
            sess.marks.chunks.push(pos..self.pos);
            let pos = self.pos;
            // Save the last full batch before a partial tail. An append can
            // still use it even if the usual checkpoint interval is longer.
            let before_tail = self.match_prefill && self.ch.at(pos, &self.hdrs) == np - 1 - pos;
            if self.plan.due(cfg.ckpt_every, pos, self.last_ck, np)
                || (cfg.ckpt_every > 0 && pos < np - 1 && (self.hdrs.contains(&pos) || before_tail))
            {
                checkpoint(dec, &mut self.st, pos, None, &self.keep)?;
                self.last_ck = pos;
            }
        } else {
            if spec {
                dec.draft(prompt[pos], pos as u32, 0)?;
            }
            if cfg.prompt_window && !want_chunk && left > MAX_COLS && !self.crosses_header(pos) {
                let ids = &prompt[pos..pos + MAX_COLS];
                gather::window(self.w, &prompt[..pos], ids, &mut self.window_ple);
                dec.window_quiet(ids, pos as u32, &self.window_ple)?;
                dec.accept(MAX_COLS as u32);
                self.pos += MAX_COLS;
            } else {
                gather::window(
                    self.w,
                    &prompt[..pos],
                    &prompt[pos..=pos],
                    &mut self.window_ple,
                );
                dec.step_quiet(prompt[pos], pos as u32, &self.window_ple)?;
                self.pos += 1;
            }
            let pos = self.pos;
            if self.plan.due(cfg.ckpt_every, pos, self.last_ck, np)
                || (cfg.ckpt_every > 0 && self.hdrs.contains(&pos) && pos < np - 1)
            {
                checkpoint(
                    dec,
                    &mut self.st,
                    pos,
                    spec.then(|| prompt[pos]),
                    &self.keep,
                )?;
                self.last_ck = pos;
            }
        }
        self.fork_checkpoint(dec, sess, cap)?;
        if self.pos >= np - 1 {
            self.prompt_done(dec)?;
        }
        Ok(())
    }

    /// Books the sequence into the session (the decoder must be on this generation's sequence) and
    /// gives the result.
    pub fn finish(mut self, sess: &mut Session) -> Generated {
        if self.phase == Phase::Rounds {
            // stopped from outside between two rounds
            self.cancelled = true;
            self.rounds_done();
        }
        if !self.cut && self.phase == Phase::Done {
            sess.fed = self.pos0;
            sess.seq = self.seq.clone();
            self.plan.mark(&mut sess.seq);
            sess.spec = self.spec;
            sess.np = self.np;
            sess.pin(self.np - 1);
            if !self.cancelled {
                sess.complete_lease(&mut self.st);
            }
            let index = std::mem::take(&mut self.index);
            sess.keep_index(self.cfg.suffix.map(|_| index));
        }
        // The last prompt token is decoded in the first generation round.
        // On a disconnect, only count prompt work actually submitted.
        if self.produced() == 0 {
            self.st.prompt_unread = self.np - self.pos;
        }
        Generated {
            tokens: self.seq.get(self.np..).unwrap_or(&[]).to_vec(),
            eog: self.eog,
            stats: self.st,
            drafts: self.drafts_log,
            first_logits: self.first_logits,
            cancelled: self.cancelled,
        }
    }
}
