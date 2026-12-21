//! Optional offline measurements, kept out of the public API and normal logs.
use super::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Default)]
pub(super) struct Trace {
    steps: Vec<Value>,
    before: usize,
    switch: Duration,
    partner: Option<usize>,
    width: usize,
}

impl Run<'_> {
    pub(in crate::engine_worker) fn selected(
        &mut self,
        width: usize,
        ids: &[usize],
        switch: Duration,
    ) {
        let g = self.gen_.as_ref().unwrap();
        if width > 0 && ids.first() == Some(&g.seq()) {
            self.sink.as_mut().unwrap().decoding(ids);
        }
        if let Some(t) = &mut self.trace {
            t.before = g.produced();
            t.switch = switch;
            t.partner = ids.iter().copied().find(|&i| i != g.seq());
            t.width = width;
        }
    }

    pub(in crate::engine_worker) fn completed_step(&mut self, elapsed: Duration, paired: bool) {
        self.sink.as_mut().unwrap().decoding(&[]);
        if let Some(t) = &mut self.trace {
            let g = self.gen_.as_ref().unwrap();
            let at = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            t.steps.push(json!({
                "unix_ns":at.as_nanos() as u64,"seq":g.seq(),"other":t.partner,
                "width":t.width,"paired":paired,"pos":g.end().map(|e|e.0),
                "committed":g.produced()-t.before,
                "switch_ns": t.switch.as_nanos() as u64,"step_ns":elapsed.as_nanos() as u64
            }));
        }
    }
}

impl Trace {
    pub(super) fn finish(self, g: &Generated) -> Value {
        let hash = g.first_logits.as_ref().map(|logits| {
            let mut h = Sha256::new();
            for x in logits {
                h.update(x.to_le_bytes());
            }
            crate::profile::hex(h)
        });
        json!({"first_logits_sha256":hash,"steps":self.steps})
    }
}
