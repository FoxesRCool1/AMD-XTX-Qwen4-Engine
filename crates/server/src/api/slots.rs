use super::*;
use crate::worker::PromptProgress;
use std::sync::Mutex;

/// Keep one coherent snapshot per running job. Queued requests have no
/// snapshot until the engine has chosen their actual cache prefix.
#[derive(Default)]
pub(super) struct Prompts(Mutex<Vec<(u64, PromptProgress)>>);

impl Prompts {
    pub(super) fn update(&self, task: u64, progress: PromptProgress) {
        let mut running = self.0.lock().unwrap();
        if let Some((_, p)) = running.iter_mut().find(|(id, _)| *id == task) {
            *p = progress;
        } else {
            running.push((task, progress));
        }
    }

    pub(super) fn remove(&self, task: u64) {
        self.0.lock().unwrap().retain(|(id, _)| *id != task);
    }
}

/// Preserve the single slot and cumulative decode count. When two jobs
/// share the decoder, prefer the one still processing a prompt.
pub(super) async fn slots(State(app): State<Arc<App>>) -> Json<Value> {
    let m = &app.metrics;
    let running = app.prompts.0.lock().unwrap();
    let (task, p) = running
        .iter()
        .find(|(_, p)| p.processed < p.total)
        .or_else(|| running.first())
        .copied()
        .unwrap_or_else(|| {
            (
                m.requests.load(Ordering::Relaxed),
                PromptProgress::default(),
            )
        });
    let busy = m.pending.load(Ordering::Relaxed) > 0;
    drop(running);
    Json(json!([{
        "id": 0,
        "n_ctx": app.ctx,
        "is_processing": busy,
        "id_task": task,
        "n_prompt_tokens": p.total,
        "n_prompt_tokens_processed": p.processed,
        "n_prompt_tokens_cache": p.cache,
        "next_token": [{"n_decoded": m.live_tokens.load(Ordering::Relaxed)}],
    }]))
}
