use super::{Gen, Instant, Sink};
use crate::worker::PromptProgress;

/// Only the original prompt counts, even when a thinking budget starts a second generation.
pub(super) struct Prefill {
    started: Instant,
    progress: PromptProgress,
}

impl Prefill {
    pub(super) fn start(g: &Gen<'_>, total: usize, sink: &mut dyn Sink) -> Self {
        // After resume the decoder stands at the actual reused prefix, which
        // can be shorter than the common prefix if a checkpoint was missing.
        let cache = g.end().unwrap().0 as usize;
        let started = g.started();
        let progress = PromptProgress {
            total,
            cache,
            processed: cache,
            elapsed: started.elapsed(),
        };
        sink.assigned(g.seq(), progress);
        Self { started, progress }
    }

    pub(super) fn advance(&mut self, g: &Gen<'_>, sink: &mut dyn Sink) {
        let Some((pos, _)) = g.end() else { return };
        let processed = pos as usize;
        // A paired step can advance only the other job. Coalesce quiet
        // windows and single steps on devices without bulk prefill.
        if processed >= self.progress.processed + 16 {
            self.progress.processed = processed;
            self.progress.elapsed = self.started.elapsed();
            sink.prompt_progress(self.progress);
        }
    }

    /// The first decode round consumes the last prompt token. Publish the
    /// final count before handing any generated tokens to the text stream.
    pub(super) fn finish(mut self, sink: &mut dyn Sink) {
        self.progress.processed = self.progress.total;
        self.progress.elapsed = self.started.elapsed();
        sink.prompt_progress(self.progress);
    }
}
