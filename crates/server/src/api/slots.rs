//! Request lifetimes, independent of the model's load state and the HTTP body permits.
use super::*;
use crate::worker::PromptProgress;
use std::sync::Mutex;

#[derive(Clone, Copy, Default)]
struct Running {
    task: u64,
    prompt: PromptProgress,
    decoded: usize,
    decoding: bool,
}

struct StateData {
    waiting: Vec<u64>,
    seats: Vec<Option<Running>>,
}

pub(super) struct Slots(Mutex<StateData>);

impl Slots {
    pub(super) fn new(capacity: usize) -> Self {
        Self(Mutex::new(StateData {
            waiting: Vec::new(),
            seats: vec![None; capacity],
        }))
    }

    pub(super) fn queue(&self, task: u64) {
        self.0.lock().unwrap().waiting.push(task);
    }

    /// The worker has routed the prompt to a resident sequence. A transient
    /// private fork never displaces the request owning the underlying seat.
    pub(super) fn assign(&self, task: u64, seat: usize, prompt: PromptProgress) {
        let mut s = self.0.lock().unwrap();
        if let Some(i) = s.waiting.iter().position(|&id| id == task)
            && s.seats[seat].is_none()
        {
            s.waiting.swap_remove(i);
            s.seats[seat] = Some(Running {
                task,
                prompt,
                decoded: 0,
                decoding: false,
            });
        }
    }

    fn update(&self, task: u64, f: impl FnOnce(&mut Running)) {
        let mut s = self.0.lock().unwrap();
        if let Some(r) = s.seats.iter_mut().flatten().find(|r| r.task == task) {
            f(r);
        }
    }

    pub(super) fn progress(&self, task: u64, prompt: PromptProgress) {
        self.update(task, |r| r.prompt = prompt);
    }

    pub(super) fn decoding(&self, task: u64, ids: &[usize]) {
        let mut s = self.0.lock().unwrap();
        if s.seats.iter().flatten().any(|r| r.task == task) {
            for (i, r) in s.seats.iter_mut().enumerate() {
                if let Some(r) = r {
                    r.decoding = ids.contains(&i);
                }
            }
        }
    }

    pub(super) fn tokens(&self, task: u64, count: usize) {
        self.update(task, |r| r.decoded += count);
    }

    pub(super) fn finish(&self, task: u64) {
        let mut s = self.0.lock().unwrap();
        if let Some(seat) = s
            .seats
            .iter_mut()
            .find(|seat| seat.is_some_and(|r| r.task == task))
        {
            *seat = None;
        } else {
            s.waiting.retain(|&id| id != task);
        }
    }

    fn pending(&self) -> usize {
        let s = self.0.lock().unwrap();
        s.waiting.len() + s.seats.iter().flatten().count()
    }

    fn snapshot(&self, ctx: usize) -> Value {
        let (seats, queued) = {
            let s = self.0.lock().unwrap();
            (s.seats.clone(), s.waiting.len())
        };
        let capacity = seats.len();
        let active = seats.iter().flatten().count();
        let width = seats.iter().flatten().filter(|r| r.decoding).count();
        let rows = seats.into_iter().enumerate().map(|(id, seat)| {
            let r = seat.unwrap_or_default();
            json!({
                "id": id, "n_ctx": ctx, "is_processing": seat.is_some(),
                "id_task": r.task, "decode_width":width, "is_decoding":r.decoding,
                "n_prompt_tokens": r.prompt.total,
                "n_prompt_tokens_processed": r.prompt.processed,
                "n_prompt_tokens_cache": r.prompt.cache,
                "next_token": [{"n_decoded": r.decoded}],
                "capacity": capacity, "active": active, "queued": queued, "pending": active + queued,
            })
        });
        Value::Array(rows.collect())
    }
}

impl App {
    /// Set from the worker configuration before the router starts accepting jobs.
    pub fn set_slot_capacity(&mut self, capacity: usize) {
        assert!(capacity > 0);
        self.slots = Slots::new(capacity);
    }

    pub(super) fn check_resident(&self, req: &Value, cached_text: bool) -> Result<(), ApiError> {
        if self.config["experimental_seqs"] == true
            && (!cached_text
                || [
                    "swarm",
                    "swarm_pair",
                    "h20_side",
                    "h20_admit",
                    "native_checkpoint",
                    "checkpoint_interval",
                    "checkpoint_read_only",
                ]
                .iter()
                .any(|&k| !req[k].is_null()))
        {
            return Err(ApiError::bad(
                "resident rotation accepts only cached text without private or swarm options",
            ));
        }
        Ok(())
    }

    /// Accepted generation requests, including those still waiting for a seat.
    pub fn pending(&self) -> usize {
        self.slots.pending()
    }
}

pub(super) async fn slots(State(app): State<Arc<App>>) -> Json<Value> {
    Json(app.slots.snapshot(app.ctx))
}

#[cfg(test)]
mod tests;
