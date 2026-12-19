//! Cold Q8 block staging for deep prefill. PF_STAGE_EXTEND=1 can reuse idle mixer scratch.

use super::*;

/// Shape of the output projection whose decoded weights are live during attention.
pub(super) const ATTN_OUT: (u32, u32) = (2048, 4096);

/// Where `pf_stage` keeps a layer's cold blocks (TODO DC3): the stage map (u32 per block of the context),
/// the count of slots given out, and the K and V stage planes of `slots` blocks. By default these
/// occupy the free space in the family region after the attention scratch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stage {
    pub(super) map: u64,
    pub(super) map_bytes: u64,
    pub(super) count: u64,
    pub(super) sk: u64,
    pub(super) sv: u64,
    pub(super) slots: u32,
}

/// Bytes of a block in one plane (4 cells × 2 kv heads of Q8_0).
const BLOCK_PLANE: u64 = 4 * 2 * 272;
/// Fewer slots than this are not worth the pass.
const STAGE_MIN: u64 = 512;

impl Stage {
    pub(super) fn configured(a: &Addrs, ctx: u32, hot: u32, gemm: &Gemm) -> Option<Stage> {
        Self::choose(
            a,
            ctx,
            hot,
            gemm.w_scratch(ATTN_OUT.0, ATTN_OUT.1),
            std::env::var("PF_STAGE_EXTEND").ok().as_deref(),
            Self::cap(),
        )
    }

    fn cap() -> u64 {
        std::env::var("PF_STAGE_SLOTS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(u64::MAX)
    }

    /// The stage in the `bytes` at `base` for a context of `ctx` cells; `None` if fewer than
    /// [`STAGE_MIN`] slots fit. `PF_STAGE_SLOTS=n` caps the slots (tests: blocks that find no slot).
    fn place(base: u64, bytes: u64, ctx: u32) -> Option<Stage> {
        Self::bounded(base, bytes, ctx, Self::cap())
    }

    pub(super) fn bounded(base: u64, bytes: u64, ctx: u32, cap: u64) -> Option<Stage> {
        base.checked_add(bytes)?;
        let map_bytes = (ctx as u64 / 4 * 4).next_multiple_of(256);
        let room = bytes.checked_sub(map_bytes + 256)?;
        let slots = (room / (2 * BLOCK_PLANE)).min(cap);
        let sk = base + map_bytes + 256;
        (slots >= STAGE_MIN).then_some(Stage {
            map: base,
            map_bytes,
            count: base + map_bytes,
            sk,
            sv: sk + slots * BLOCK_PLANE,
            slots: u32::try_from(slots).ok()?,
        })
    }

    /// TODO DC3: the stage in the family region (at `fam`, `fam_bytes`) beyond the attention scratch's
    /// `used` bytes, on a tiered cache only.
    pub(super) fn in_family(
        fam: u64,
        fam_bytes: u64,
        used: u64,
        ctx: u32,
        tiered: bool,
    ) -> Option<Stage> {
        if !tiered {
            return None;
        }
        Stage::place(fam.checked_add(used)?, fam_bytes.checked_sub(used)?, ctx)
    }

    /// Once the five input GEMMs have finished, only the decoded output projection
    /// remains live between the start of the weight scratch and the residual.
    /// The output GEMM will write `a.out` in this range after the final attention
    /// barrier. All stage reads have completed by then.
    fn choose(
        a: &Addrs,
        ctx: u32,
        hot: u32,
        projection_bytes: u64,
        extend: Option<&str>,
        cap: u64,
    ) -> Option<Stage> {
        let Some(base) = a.wbig.checked_add(projection_bytes) else {
            return a.stage;
        };
        if extend != Some("1")
            || hot < crate::attn::HOT_MIN
            || hot >= ctx
            || !hot.is_multiple_of(1024)
            || ctx > 1_048_576
            || !ctx.is_multiple_of(4)
            || projection_bytes == 0
            || !base.is_multiple_of(16)
            || base > a.mixed
            || a.mixed >= a.out
            || a.out >= a.res.min(a.fam)
            || (a.res > a.fam && !cfg!(feature = "kv-sweep"))
        {
            return a.stage;
        }
        Self::bounded(base, a.res.min(a.fam) - base, ctx, cap)
            .filter(|new| a.stage.is_none_or(|old| new.slots > old.slots))
            .or(a.stage)
    }

    /// The stage `o` bytes on: [`Prefill::plan`] places it by offsets in the scratch, and the scratch
    /// buffer's address makes them the addresses the kernels get.
    pub(super) fn at(self, o: u64) -> Stage {
        Stage {
            map: self.map + o,
            count: self.count + o,
            sk: self.sk + o,
            sv: self.sv + o,
            ..self
        }
    }
}

impl Decoder<'_> {
    /// Parity test hook. Compare the live state at a matching saved checkpoint.
    #[doc(hidden)]
    pub fn pf_debug_snapshot(
        &mut self,
        len: u32,
        write: impl FnOnce(&[u8]) -> bool,
    ) -> Result<bool> {
        if !self.prefill_ready(len) {
            return Ok(false);
        }
        self.export_snapshot(0..len, |parts, _| write(&parts.concat()))
    }

    /// Parity test hook. Recompute the original family placement before each
    /// arm. A test cap can shrink the chosen area to force repeated misses.
    #[doc(hidden)]
    pub fn set_pf_stage_extension(
        &mut self,
        extend: bool,
        cap: Option<u32>,
    ) -> Result<Option<(bool, u32)>> {
        self.set_pf_stage(true)?;
        let hot = self.kv_hot().unwrap_or(0);
        let pf = self.pf.as_mut().unwrap();
        let a = &mut pf.a;
        let used = attn_s(0, pf_max().into(), self.ctx, hot != 0).1;
        a.stage = Stage::in_family(a.fam, a.fam_bytes, used, self.ctx, hot != 0);
        let live = pf.gemm.w_scratch(ATTN_OUT.0, ATTN_OUT.1);
        let flag = extend.then_some("1");
        a.stage = Stage::choose(a, self.ctx, hot, live, flag, Stage::cap()).and_then(|mut st| {
            st.slots = st.slots.min(cap.unwrap_or(u32::MAX));
            st.sv = st.sk + u64::from(st.slots) * BLOCK_PLANE;
            (u64::from(st.slots) >= STAGE_MIN).then_some(st)
        });
        Ok(a.stage.map(|st| (st.map < a.fam, st.slots)))
    }

    /// Toggle staging and enable per-layer snapshots for the stage parity test.
    pub fn set_pf_stage(&mut self, on: bool) -> Result<()> {
        self.prefill_alloc()?;
        let pf = self.pf.as_mut().unwrap();
        pf.stage_on = on;
        pf.stage_samples = Some(0);
        Ok(())
    }

    /// Debug (TODO DC3): call `set_pf_stage` before the chunk or enable stage stats.
    /// Without a snapshot subsequent sublayers may have overwritten the counter.
    pub fn pf_stage_count(&self) -> Result<Option<(u32, u32)>> {
        let Some(pf) = self.pf.as_ref() else {
            return Ok(None);
        };
        let Some(st) = pf.a.stage.filter(|_| pf.stage_on) else {
            return Ok(None);
        };
        let mut w = [0u8; 4];
        let Some(layers @ 1..) = pf.stage_samples else {
            return Ok(None);
        };
        self.gpu
            .download(&pf.ple_emb, 4 * (layers - 1) as u64, &mut w)?;
        Ok(Some((st.slots, u32::from_le_bytes(w))))
    }

    pub(super) fn trace_stage(&self, line: &mut String) -> Result<()> {
        use std::fmt::Write;
        let pf = self.pf.as_ref().unwrap();
        let Some(st) = pf.a.stage else {
            return Ok(());
        };
        let area = if st.map < pf.a.fam { "mixer" } else { "family" };
        write!(line, " stage_area={area} stage_slots={}", st.slots).unwrap();
        if let Some(n @ 1..) = pf.stage_samples.filter(|_| pf.stage_on) {
            let mut bytes = [0; 4 * (N_LAYER / 4)];
            let counts = &mut bytes[..4 * n];
            // Mapped BAR, after barrier_host and the submission fence. No GPU work.
            self.gpu.download(&pf.ple_emb, 0, counts)?;
            let mut missed = 0_u64;
            line.push_str(" stage_claims=");
            for (i, b) in counts.chunks_exact(4).enumerate() {
                let claims = u32::from_le_bytes(b.try_into().unwrap());
                missed += u64::from(claims.saturating_sub(st.slots));
                if i > 0 {
                    line.push(',');
                }
                write!(line, "{claims}").unwrap();
            }
            write!(line, " stage_overflow={missed}").unwrap();
        }
        Ok(())
    }
}

#[test]
fn stage_extension_opt_in_and_limits() {
    let ctx = 524288;
    let (mut a, _) = Prefill::plan(ctx, 90112, 2048, 2048);
    let live = gemm::w_bytes(ATTN_OUT.0, ATTN_OUT.1);
    // An explicit family stage makes the trigger test independent of PF_STAGE_SLOTS.
    a.stage = Stage::bounded(a.fam, 4 << 20, ctx, 600);
    let original = a.stage.unwrap();
    let pick = |a: &Addrs, hot, mode, cap| Stage::choose(a, ctx, hot, live, mode, cap);
    for mode in [None, Some(""), Some("0"), Some("true"), Some("10")] {
        assert_eq!(pick(&a, 90112, mode, u64::MAX), Some(original));
    }
    for hot in [0, 1024, 4097, ctx, ctx + 1024] {
        assert_eq!(pick(&a, hot, Some("1"), u64::MAX), Some(original));
    }
    for cap in [0, 511, 512, 600] {
        assert_eq!(pick(&a, 90112, Some("1"), cap), Some(original));
    }
    let extra = pick(&a, 90112, Some("1"), 601).unwrap();
    assert_eq!(extra.slots, 601);
    assert_eq!(extra.map, a.wbig + live);
    a.stage = None;
    assert_eq!(pick(&a, 90112, Some("1"), 511), None);
    assert_eq!(pick(&a, 90112, Some("1"), 512).unwrap().slots, 512);
    a.stage = Some(original);
    for (bad_ctx, weight) in [
        (524287, live),
        (1048580, live),
        (ctx, 0),
        (ctx, live + 1),
        (ctx, u64::MAX),
    ] {
        assert_eq!(
            Stage::choose(&a, bad_ctx, 90112, weight, Some("1"), u64::MAX),
            Some(original)
        );
    }
    a.res = a.out;
    assert_eq!(pick(&a, 90112, Some("1"), u64::MAX), Some(original));
    a.wbig = u64::MAX;
    assert_eq!(pick(&a, 90112, Some("1"), u64::MAX), Some(original));
    assert_eq!(Stage::bounded(32, u64::MAX, ctx, 600), None);
    assert_eq!(Stage::bounded(0, u64::MAX, ctx, u64::MAX), None);
    assert_eq!(Stage::in_family(0, 0, 256, ctx, true), None);
    assert_eq!(Stage::in_family(u64::MAX, 1, 1, ctx, true), None);
}

#[test]
fn stage_extension_disjoint_from_live_buffers() {
    assert!(!(0..=1).any(is_attn)); // PLE input has been consumed before telemetry.
    for ctx in [262144, 393216, 524288, 786432, 1048576] {
        for n in (64..=PF_MAX).step_by(64) {
            let (mut a, plan) = Prefill::plan(ctx, 16384, n, n);
            let old = a.stage;
            a.stage = None; // exercise the alternative even if the family stage is larger
            for parts in [1, 2] {
                let live = parts * gemm::w_bytes(ATTN_OUT.0, ATTN_OUT.1);
                let st = Stage::choose(&a, ctx, 16384, live, Some("1"), u64::MAX).unwrap();
                assert_eq!(st.map, a.wbig + live);
                assert_eq!(st.map_bytes, u64::from(ctx));
                assert_eq!(st.count, st.map + st.map_bytes);
                assert!(st.count + 16 <= st.sk);
                let plane = u64::from(st.slots) * BLOCK_PLANE;
                assert_eq!(st.sv, st.sk + plane);
                assert!(st.sv + plane <= a.res);
                assert!(a.res + u64::from(n) * 8192 * 4 <= a.fam);
                assert!(a.fam + a.fam_bytes <= plan.bytes());
                a.stage = old;
                let chosen = Stage::choose(&a, ctx, 16384, live, Some("1"), u64::MAX).unwrap();
                assert_eq!(chosen.slots, st.slots.max(old.map_or(0, |s| s.slots)));
                if n == 2048 && parts == 1 {
                    println!(
                        "ctx={ctx} scratch={} family_slots={} selected_slots={}",
                        plan.bytes(),
                        old.map_or(0, |s| s.slots),
                        chosen.slots
                    );
                }
                a.stage = None;
            }
        }
    }
}

#[test]
fn routed_batches_keep_the_family_separate_from_the_residual() {
    let live = gemm::w_bytes(ATTN_OUT.0, ATTN_OUT.1);
    for ctx in [131072, 262144, 393216, 524288, 786432, 1048576] {
        for hot in [16384, ctx] {
            for chunk in [1024, 2048] {
                for batch in [4096, 8192] {
                    let (a, plan) = Prefill::plan(ctx, hot, chunk, batch);
                    let expected = Decoder::prefill_batch_plan_for_ring(ctx, hot, chunk, batch);
                    assert_eq!(plan.bytes(), expected.bytes());
                    assert!(a.fam + a.fam_bytes <= a.res);
                    assert!(a.res + u64::from(batch) * 8192 * 4 <= a.wide.out);
                    let chosen = Stage::choose(&a, ctx, hot, live, Some("1"), u64::MAX);
                    if !cfg!(feature = "kv-sweep") {
                        assert_eq!(chosen, a.stage);
                    } else if chosen != a.stage {
                        let x = chosen.unwrap();
                        assert!(x.sv + (x.sv - x.sk) <= a.fam);
                    }
                    if let Some(st) = a.stage {
                        assert!(hot < ctx);
                        let attention = attn_s(0, chunk.into(), ctx, true).1;
                        assert!(st.map >= a.fam + attention);
                        assert!(st.sv + (st.sv - st.sk) <= a.fam + a.fam_bytes);
                    }
                }
            }
        }
    }
}
