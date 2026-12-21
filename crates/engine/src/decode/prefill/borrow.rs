//! Single cold batch, pinned KV. No scratch aliases survive the final fence.
use super::*;

pub(super) fn enabled(u: u32) -> bool {
    cfg!(feature = "kv-sweep") && u == 16384
}

pub(super) fn ple_cap(u: u32) -> u32 {
    if enabled(u) { 2048 } else { u }
}

pub(super) fn storage(u: u32) -> u32 {
    if enabled(u) { 8192 } else { u }
}

// Rebase on two independently checked allocations. All offsets are relative
// to the actual planner, never hard-coded offsets of the historical build.
impl Decoder<'_> {
    #[cfg(feature = "kv-sweep")]
    pub(crate) fn prompt_batch_limit(&self, pos: usize, total: usize, private: bool) -> usize {
        let u = pf_batch() as usize;
        if !enabled(u as u32) {
            return u;
        }
        if pos == 0
            && !private
            && total > 8192
            && total <= 261887
            && pf_max() == 2048
            && xtx::enabled(self.gpu)
            && self.ctx == 524288
            && matches!(self.kv_hot, 61440 | 90112)
            && self
                .sweep
                .as_ref()
                .is_some_and(|p| p.layout.pages == 280 && !p.layout.bounded && p.pinned)
            && self.pf_sel.is_none()
        {
            u
        } else {
            8192
        }
    }
    #[cfg(not(feature = "kv-sweep"))]
    pub(crate) fn prompt_batch_limit(&self, _: usize, _: usize, _: bool) -> usize {
        pf_batch() as usize
    }
    pub(super) fn borrow_layout(&self, pf: &Prefill, n: u32, pos: u32) -> Result<Addrs> {
        let invalid = || gpu::Error::Missing("invalid borrowed ring range".into());
        let pool = self.sweep.as_ref().ok_or_else(invalid)?;
        let (lo, hi) = pool.workspace(n).ok_or_else(invalid)?;
        let (mut a, plan) = Prefill::logical(
            Some(&self.gpu.name),
            self.ctx,
            self.kv_hot,
            pf_max(),
            pf_batch(),
        );
        let prefix = a.res;
        let size = plan.bytes().checked_sub(prefix).ok_or_else(invalid)?;
        if pos != 0
            || n > pf_batch()
            || pf.xtx.is_none()
            || self.ctx != 524288
            || !matches!(self.kv_hot, 61440 | 90112)
            || lo.checked_add(prefix).is_none_or(|end| end > hi)
            || size > pf.buf.size
            || pf.pair.as_ref().and_then(|p| p.local.as_ref()).is_none()
        {
            return Err(invalid());
        }
        let base = pf.buf.addr;
        pool.buf.check_addr("borrowed prefix", lo, prefix);
        pf.buf.check_addr("persistent rows", base, size);
        for x in [
            &mut a.xn16,
            &mut a.li,
            &mut a.g,
            &mut a.mixed,
            &mut a.mixed16,
            &mut a.out,
            &mut a.wd,
            &mut a.wu,
            &mut a.wbig,
            &mut a.fam,
            &mut a.xn16_lo,
            &mut a.mixed16_lo,
        ] {
            assert!(*x < prefix);
            *x += lo;
        }
        for x in [
            &mut a.res,
            &mut a.scale,
            &mut a.lo16,
            &mut a.xn32,
            &mut a.lo32,
            &mut a.lo16_lo,
            &mut a.hc,
            &mut a.dsum,
        ]
        .into_iter()
        .chain(a.inj.iter_mut())
        {
            *x = base + x.checked_sub(prefix).ok_or_else(invalid)?;
        }
        a.wide = a.wide.moved(base.checked_sub(prefix).ok_or_else(invalid)?);
        (a.step, a.rounds, a.ple) = (pf.a.step, pf.a.rounds, pf.a.ple);
        a.stage = None; // pinned pair.local reads both planes, never a tiered miss
        Ok(a)
    }
    pub(super) fn family_owner<'a>(&'a self, pf: &'a Prefill) -> &'a Buffer {
        if pf.a.xn16 == pf.buf.addr {
            &pf.buf
        } else {
            let b = &self.sweep.as_ref().expect("active ring loan").buf;
            b.check_addr("family", pf.a.fam, pf.a.fam_bytes);
            b
        }
    }
}

#[cfg(feature = "kv-sweep")]
#[test]
fn loan_ranges() {
    // Tests default to split precision. Use an isolated F16 process so parallel
    // tests retain their format, and check both supported ring sizes.
    if prefill_format() != PrefillFormat::F16 {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .env("PF_F16", "1")
            .args(["--exact", "decode::prefill::borrow::loan_ranges"])
            .output()
            .unwrap();
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
            "{result:?}"
        );
        return;
    }
    assert!(enabled(16384));
    for hot in [61440, 90112] {
        check_ranges(hot);
    }
}

#[cfg(all(test, feature = "kv-sweep"))]
fn check_ranges(hot: u32) {
    let ctx = 524288;
    let (_, real) = Prefill::plan(ctx, hot, 2048, 16384);
    let (_, control) = Prefill::plan(ctx, hot, 2048, 8192);
    let (a, logical) = Prefill::logical(None, ctx, hot, 2048, 16384);
    let end = 10 * AttnCache::host_bytes(hot, true);
    let plane = 10 * 16384 * sweep::CELL;
    let b = 1u64 << 33;
    for n in 8193..=16384 {
        let w = sweep::Window::plan(0, n, 0, true, 280).unwrap();
        for layer in 0..10 {
            assert!(u64::from(w.physical(n - 1, layer) + 1) * sweep::CELL <= plane);
        }
        assert!(w.pin >= n);
    }
    assert!(2 * plane + a.res <= end);
    assert_eq!(real.bytes(), control.bytes());
    assert!(logical.bytes() - a.res <= real.bytes());
    assert!(Decoder::prefill_bar_bytes(16384) < Decoder::prefill_bar_bytes(8192));
    assert!(b.checked_add(end).is_some() && (u64::MAX - end + 1).checked_add(end).is_none());
    eprintln!(
        "loan plane={plane} prefix={} limit={end} primary={} reserve={} bar={}",
        a.res,
        logical.bytes() - a.res,
        real.bytes(),
        Decoder::prefill_bar_bytes(16384)
    );
}
