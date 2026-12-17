use super::{Batch, MatVec, Variant, mvr_ahead};

impl MatVec {
    pub(super) fn trace_dispatch(&self, name: &str, key: Variant, k: u64, rows: u32, bt: &Batch) {
        if let Some(t) = &self.trace {
            t.borrow_mut().push(format!(
                "{name} K={k} rows={rows} cols={} expert_cols={} slots={} key={key:?} wave={} ahead={}",
                bt.cols, bt.expert_cols, bt.slots, key.5, mvr_ahead()
            ));
        }
    }
}
