//! Weight placement against one immutable heap snapshot.
use super::*;

impl Cost {
    /// None selects the smallest feasible spill. An explicit count never changes.
    pub fn choose(
        &self,
        model: &Model,
        s: &Snapshot,
        count: Option<usize>,
        order: &SpillOrder,
    ) -> Result<Admission, String> {
        self.choose_serving(model, s, count, order, true)
    }

    pub fn choose_serving(
        &self,
        model: &Model,
        s: &Snapshot,
        count: Option<usize>,
        order: &SpillOrder,
        mtp: bool,
    ) -> Result<Admission, String> {
        self.choose_reported(model, s, count, order, mtp, |_| {})
    }

    /// Expose the final rejected layout for diagnostics. A caller never owns
    /// an unchecked admission, even when printing the failed plan.
    pub fn choose_reported(
        &self,
        model: &Model,
        s: &Snapshot,
        count: Option<usize>,
        order: &SpillOrder,
        mtp: bool,
        mut rejected: impl FnMut(&Admission),
    ) -> Result<Admission, String> {
        s.validate()?;
        let max = count.unwrap_or(decode::N_LAYER);
        if max > decode::N_LAYER {
            return Err("host expert layers must be 0 to 40".into());
        }
        let shared = s.indices[0] == s.indices[1];
        let mut last = String::new();
        for n in count.unwrap_or(0)..=max {
            // Hold the experiment's weight placement fixed across changes in
            // free visible VRAM. Leave BAR for mapped serving inputs.
            let fixed =
                cfg!(feature = "kv-sweep") && std::env::var("PF_KV_BUDGET").as_deref() == Ok("1");
            let mut p = order.serving_plan(model, !fixed, n, mtp);
            if !fixed
                && !shared
                && p.bytes(Heap::Bar) + self.bar.max(weights::BAR_KEEP) > s.effective(1).free()
            {
                p = order.serving_plan(model, false, n, mtp);
            }
            let a = self.price(p, order.layers(n), s)?;
            if let Err(e) = a.check(s) {
                if n == max || a.need[0] <= s.effective(0).free() {
                    rejected(&a);
                }
                if a.need[0] <= s.effective(0).free() {
                    return Err(format!("at {n} host layers: {e}"));
                }
                last = e;
            } else {
                return Ok(a);
            }
        }
        Err(last)
    }
}
