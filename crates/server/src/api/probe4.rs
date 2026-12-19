//! An in-process capability, never a route. Bind a one-use ticket to a
//! completed main request and invalidate it on any later admission.
use super::*;
use std::sync::Weak;
use std::time::Instant;
use tokio::sync::oneshot;

const PRIMARY: &str = "9ac1d6d207656af457571f7acd06896f0af1a71c40cd14ea1c99d2c1d2bd1832";
const TABLE: &str = "419b93856e79a6f2338160d98d3b6b75042c57786af92c3010405b7b808dc4b4";

/// The harness derives this from its turn, instruction revision, workspace
/// fingerprint, tool schema and immutable evidence. No model-supplied ID.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Binding(pub [u8; 32]);

impl Binding {
    pub fn from_snapshot(req: &Value) -> Self {
        use sha2::{Digest, Sha256};
        Self(Sha256::digest(req.to_string().as_bytes()).into())
    }
}

pub struct Ticket {
    app: Weak<App>,
    generation: u64,
    epoch: u64,
    until: Instant,
    binding: Binding,
    owner: String,
}

pub struct Result4 {
    pub generation: u64,
    pub binding: Binding,
    /// Fixed RFPS order. The fourth row has reversed candidate order.
    pub scores: [[f32; 2]; 4],
    pub trace: engine::spec::GroupTrace,
}

pub struct Job {
    pub(crate) owner: String,
    pub(crate) prompts: [Vec<u32>; 4],
    pub(crate) labels: [u32; 2],
    ticket: Ticket,
    stop: Arc<AtomicBool>,
    done: oneshot::Sender<Result<Result4, Failure>>,
    busy: Arc<AtomicBool>,
}

impl Ticket {
    fn current(&self, app: &App) -> bool {
        self.app.as_ptr() == std::ptr::from_ref(app)
            && self.until > Instant::now()
            && app.loaded.load(Ordering::Acquire)
            && !app.stopped.load(Ordering::Acquire)
            && app.worker_epoch.load(Ordering::Acquire) == self.epoch
            && app.metrics.requests.load(Ordering::Acquire) == self.generation
            && app.metrics.pending.load(Ordering::Acquire) == 0
    }
}

impl Job {
    pub(crate) fn check(&self) -> gpu::Result<()> {
        if self.stop.load(Ordering::Acquire)
            || self.done.is_closed()
            || self
                .ticket
                .app
                .upgrade()
                .is_none_or(|app| !self.ticket.current(&app))
        {
            return Err(gpu::Error::Cancelled);
        }
        Ok(())
    }
    pub(crate) fn result(&self, scores: [[f32; 2]; 4], trace: engine::spec::GroupTrace) -> Result4 {
        Result4 {
            generation: self.ticket.generation,
            binding: self.ticket.binding,
            scores,
            trace,
        }
    }
    pub(crate) fn finish(self, result: Result<Result4, Failure>) {
        self.busy.store(false, Ordering::Release);
        let _ = self.done.send(result);
    }
}

fn refused() -> Failure {
    Failure::Unavailable("private score unavailable".into())
}

impl App {
    /// These two capabilities are distinct from public H20 text. There is
    /// no way for a remote worker to grant them to the agent.
    pub fn private_scores(&self) -> bool {
        let c = &self.config;
        std::env::var("CRIMSON_PROBE4").as_deref() == Ok("shadow")
            && c["h20_side"] == true
            && c["kv"] == "q8_0"
            && c["seqs"] == 1
            && self.vision.is_none()
            && c["ngram"]["primary_sha256"] == PRIMARY
            && c["ngram"]["file_sha256"] == TABLE
            && c["host_expert_layers"] == 0
            && c["text_only"] != true
    }

    pub fn probe_ticket(
        self: &Arc<Self>,
        session: &str,
        branch: &str,
        binding: Binding,
        until: Instant,
    ) -> Option<Ticket> {
        if !self.private_scores()
            || session.is_empty()
            || branch.is_empty()
            || session.len() > 160
            || branch.len() > 80
        {
            return None;
        }
        let t = Ticket {
            app: Arc::downgrade(self),
            generation: self.metrics.requests.load(Ordering::Acquire),
            epoch: self.worker_epoch.load(Ordering::Acquire),
            until,
            binding,
            owner: json!([session, branch]).to_string(),
        };
        (t.generation != 0 && t.current(self)).then_some(t)
    }

    /// The caller must compare the returned binding with its live snapshot
    /// once more. Dropping this future cancels the worker at a safe boundary.
    pub async fn probe_four(
        &self,
        ticket: Ticket,
        binding: Binding,
        rendered: [&str; 4],
        stop: Arc<AtomicBool>,
    ) -> Result<Result4, Failure> {
        if !ticket.current(self)
            || binding != ticket.binding
            || stop.load(Ordering::Acquire)
            || !self.private_scores()
            || rendered.iter().any(|s| s.len() > 4 << 20)
        {
            return Err(refused());
        }
        let mut prompts = std::array::from_fn(|_| Vec::new());
        let [Some(a), Some(b)] = ["A", "B"].map(|v| self.tok.token_id(v)) else {
            return Err(refused());
        };
        if a == b || self.tok.special_ids().iter().any(|&v| v == a || v == b) {
            return Err(refused());
        }
        for (p, text) in prompts.iter_mut().zip(rendered) {
            *p = self.tok.encode(text, true);
            if p.is_empty() || p.len() > self.ctx {
                return Err(refused());
            }
            for (label, id) in [("A", a), ("B", b)] {
                let extended = self.tok.encode(&format!("{text}{label}"), true);
                if extended.strip_prefix(p.as_slice()) != Some(&[id][..]) {
                    return Err(refused());
                }
            }
        }
        let (done, rx) = oneshot::channel();
        {
            let _admission = self.awake().map_err(|_| refused())?;
            if !ticket.current(self) || self.probe_busy.swap(true, Ordering::AcqRel) {
                return Err(refused());
            }
            let job = Job {
                prompts,
                labels: [a, b],
                owner: ticket.owner.clone(),
                ticket,
                stop,
                done,
                busy: self.probe_busy.clone(),
            };
            if self.jobs.send(Command::Probe4(Box::new(job))).is_err() {
                self.probe_busy.store(false, Ordering::Release);
                return Err(refused());
            }
        }
        rx.await.map_err(|_| refused())?
    }
}
