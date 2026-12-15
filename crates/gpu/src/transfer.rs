//! Diagnostic counters for completed Vulkan commands. A mapped load/store
//! has no vkCmdCopyBuffer and is deliberately absent from the byte totals.
use super::*;

#[derive(Clone, Copy, Default)]
pub(crate) struct Copies {
    up: u64,
    down: u64,
    local: u64,
    host: u64,
}

impl Copies {
    pub(crate) fn add(&mut self, src: Heap, dst: Heap, n: u64) {
        let field = match (src, dst) {
            (Heap::Host, Heap::Host) => &mut self.host,
            (Heap::Host, _) => &mut self.up,
            (_, Heap::Host) => &mut self.down,
            _ => &mut self.local,
        };
        *field += n;
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Transfers {
    pub(crate) copies: Copies,
    pub(crate) bar_upload: u64,
    pub(crate) bar_download: u64,
    pub(crate) staging_wait: f64,
    pub(crate) staging_submit: f64,
    dispatch_us: f64,
    copy_us: f64,
    mixed_us: f64,
    other_us: f64,
}

impl Gpu {
    pub(super) fn completed(&self, c: &Commands<'_>, us: f64) {
        let mut t = self.transfers.get();
        let x = c.copies;
        t.copies.up += x.up;
        t.copies.down += x.down;
        t.copies.local += x.local;
        t.copies.host += x.host;
        match (c.n_dispatch > 0, x.up + x.down + x.host + x.local > 0) {
            (true, true) => t.mixed_us += us,
            (true, false) => t.dispatch_us += us,
            (false, true) => t.copy_us += us,
            (false, false) => t.other_us += us,
        }
        self.transfers.set(t);
    }

    /// Cumulative across all slots. Only take request differences in serial runs.
    pub fn report_transfers(&self, stage: &str) {
        let t = self.transfers.get();
        let k = self.clock();
        let x = t.copies;
        eprintln!(
            "transfer stage={stage} h2d={} d2h={} d2d={} h2h={} bar_upload={} bar_download={} stage_wait_s={} stage_submit_s={} wait_s={} submit_s={} stamps_s={} dispatch_us={} copy_us={} mixed_us={} other_us={}",
            x.up,
            x.down,
            x.local,
            x.host,
            t.bar_upload,
            t.bar_download,
            t.staging_wait,
            t.staging_submit,
            k.wait_s,
            k.submit_s,
            k.stamps_s,
            t.dispatch_us,
            t.copy_us,
            t.mixed_us,
            t.other_us
        );
    }
}
#[test]
fn bar_is_device_memory() {
    use Heap::*;
    let mut x = Copies::default();
    for (i, (a, b)) in [
        (Host, Bar),
        (Host, Device),
        (Bar, Host),
        (Device, Host),
        (Device, Bar),
        (Host, Host),
    ]
    .into_iter()
    .enumerate()
    {
        x.add(a, b, i as u64 + 1);
    }
    assert_eq!((x.up, x.down, x.local, x.host), (3, 7, 5, 6));
}
