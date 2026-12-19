//! Optional cold-read accounting for DC3. Replay the final selection against the actual
//! map. PF_STAGE_PROBE additionally counts the address branches in independent attention.
//! These are logical Q8 payload bytes. Cache hits, link transactions and scale reloads
//! need separate hardware counters.

use super::*;

pub(super) fn enabled() -> bool {
    static STATS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    trace::on() && *STATS.get_or_init(|| std::env::var("PF_STAGE_STATS").is_ok_and(|v| v == "1"))
}

const LAYERS: usize = N_LAYER / 4;
const RECORD: usize = 48;
const OFFSET: usize = 64; // the first 10 words of the PLE input hold the stage claim counts
pub(super) const PLE_END: usize = OFFSET + LAYERS * RECORD;
pub(super) const SCRATCH_MAX: u64 = 64 + (1_048_576 / 4 / 32) * 4;
const CELL: u64 = 2 * 2 * 272; // K and V, each with two Q8 heads
const _: () = assert!(4 * LAYERS <= OFFSET && OFFSET + LAYERS * RECORD <= 2048 * 4);

#[repr(C)]
#[derive(Clone, Copy)]
struct Replay {
    sel: u64,
    smap: u64,
    seen: u64,
    totals: u64,
    pos0: u32,
    cutoff: u32,
    slots: u32,
    blocks: u32,
}
unsafe impl Args for Replay {}

pub(super) struct Stats {
    replay: Kernel,
    direct: Option<Kernel>,
    base: u64,
    hot: u32,
    blocks: u32,
}

impl Stats {
    pub(super) fn new(gpu: &Gpu, ctx: u32, hot: u32, base: u64) -> Result<Option<Self>> {
        if !enabled() || hot == 0 || hot >= ctx {
            return Ok(None);
        }
        let direct = std::env::var("PF_STAGE_PROBE").is_ok_and(|v| v == "1");
        Ok(Some(Self {
            replay: gpu.kernel("pf_stage_stats", kernels::PF_STAGE_STATS, 32, &[])?,
            direct: direct
                .then(|| gpu.kernel("pf_stage_probe", kernels::XP_PF_STAGE_PROBE, 32, &[0, hot]))
                .transpose()?,
            base,
            hot,
            blocks: ctx / 4,
        }))
    }

    pub(super) fn kernels(self) -> impl Iterator<Item = Kernel> {
        std::iter::once(self.replay).chain(self.direct)
    }

    pub(super) fn probe(&self) -> Option<(&Kernel, u64)> {
        self.direct.as_ref().map(|k| (k, self.base + 32))
    }

    pub(super) fn begin(&self, r: &mut Recorder, pf: &Prefill) {
        // Pair::new excludes exact mode. The f32 input scratch is consequently
        // idle throughout the chunk. A single bitmap serves every layer in turn.
        let bytes = 64 + u64::from(self.blocks.div_ceil(32)) * 4;
        assert!(!pf.exact && self.base == pf.a.xn32);
        assert!(bytes <= SCRATCH_MAX && bytes <= u64::from(EXACT_MAX) * 8192 * 4);
        pf.buf.check_addr("DC3 stats", self.base, bytes);
        r.section("dc3_start");
        r.fill(&pf.buf, self.base - pf.buf.addr, bytes, 0);
        r.barrier();
        r.section("dc3_stats_clear");
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn finish(
        &self,
        r: &mut Recorder,
        pf: &Prefill,
        stage: Option<&Stage>,
        sel: u64,
        ia: usize,
        pos0: u32,
        n: u32,
        ring_end: u32,
    ) {
        // After the final combine barrier, before the next mixer reuses the map.
        // Query pairing and causal pairs are only used while the cutoff is zero.
        const { assert!(TOP_BLOCKS == 512) };
        assert!(ia < LAYERS);
        pf.buf.check_addr(
            "DC3 selections",
            sel,
            u64::from(n) * (u64::from(TOP_BLOCKS) + 4) * 4,
        );
        r.section("dc3_start");
        r.dispatch(
            &self.replay,
            [n, 1, 1],
            &Replay {
                sel,
                smap: stage.map_or(0, |s| s.map),
                seen: self.base + 64,
                totals: self.base,
                pos0,
                cutoff: ring_end.saturating_sub(self.hot),
                slots: stage.map_or(0, |s| s.slots),
                blocks: self.blocks,
            },
        );
        r.barrier();
        // PLE input was consumed at layer 1. barrier_host at the end of the chunk
        // makes all ten records available after the existing submission fence.
        r.copy(
            &pf.buf,
            self.base - pf.buf.addr,
            &pf.ple_emb,
            (OFFSET + ia * RECORD) as u64,
            RECORD as u64,
        );
        r.section("dc3_stats");
    }
}

#[derive(Debug)]
struct Counts {
    staged: u64,
    overflow: u64,
    fallback_cells: u64,
    valid: bool,
}

fn validate(words: &[u64; 12], slots: u64, claims: u64, direct: bool) -> Counts {
    let [
        requests,
        unique,
        fallback,
        missed,
        mixed_requests,
        mixed_cells,
        bad,
        _,
        k0,
        k1,
        v0,
        v1,
    ] = *words;
    let staged = slots.min(unique);
    let fallback_cells = 4 * fallback + mixed_cells;
    let valid = bad == 0
        && claims == if slots == 0 { 0 } else { unique }
        && requests >= unique
        && fallback <= requests
        && missed <= fallback
        && missed == unique - staged
        && (missed > 0 || fallback == 0)
        && (slots > 0 || fallback == requests)
        && mixed_cells >= mixed_requests
        && mixed_cells <= 3 * mixed_requests
        && (!direct
            || [k0, k1, v0, v1]
                == [
                    2 * fallback_cells,
                    2 * fallback_cells,
                    16 * fallback_cells,
                    16 * fallback_cells,
                ]);
    Counts {
        staged,
        overflow: if slots > 0 { missed } else { 0 },
        fallback_cells,
        valid,
    }
}

impl Decoder<'_> {
    pub(super) fn emit_stage_stats(&self, pos: u32, n: u32) -> Result<()> {
        let pf = self.pf.as_ref().unwrap();
        let stats = pf.pair.as_ref().and_then(|p| p.stats.as_ref());
        let deep = self.kv_hot().is_some() && !self.k.attn.shallow();
        let supported = self.kv_q8 && pf.pair.is_some() && (!deep || stats.is_some());
        let active = deep && supported;
        let direct = active && stats.is_some_and(|s| s.direct.is_some());
        let available =
            pf.a.stage
                .filter(|_| self.kv_hot().is_some() && pf.stage_on);
        let area = available.map_or(
            "none",
            |s| if s.map < pf.a.fam { "mixer" } else { "family" },
        );
        let slots = available.map_or(0, |s| u64::from(s.slots));
        let layers = std::env::var("PF_LAYERS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(N_LAYER)
            .min(N_LAYER)
            / 4;
        let mut bytes = [0; PLE_END];
        let captured = active && pf.stage_samples == Some(layers);
        if captured {
            // Mapped BAR only. No queue submission, wait or staging allocation.
            self.gpu.download(&pf.ple_emb, 0, &mut bytes)?;
        }
        let word = |i: usize| u64::from(u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap()));
        for ia in 0..layers {
            let layer = 4 * ia + 3;
            let claims = if slots == 0 { 0 } else { word(4 * ia) };
            let words = std::array::from_fn(|i| word(OFFSET + ia * RECORD + 4 * i));
            let [
                requests,
                unique,
                fallback,
                _,
                mixed_requests,
                mixed_cells,
                _,
                _,
                k0,
                k1,
                v0,
                v1,
            ] = words;
            let Counts {
                staged,
                overflow,
                fallback_cells,
                valid,
            } = validate(&words, slots, claims, direct);
            let validated = supported && (!active || captured) && valid;
            let stage_bytes = staged * 4 * CELL;
            let fallback_bytes = fallback_cells * CELL;
            let logical = stage_bytes + fallback_bytes;
            eprintln!(
                "pf_trace stage pos={pos} n={n} layer={layer} area={area} slots={slots} unique={unique} \
                 claims={claims} staged={staged} overflow={overflow} requests={requests} fallback={fallback} \
                 mixed_requests={mixed_requests} mixed_cells={mixed_cells} fallback_cells={fallback_cells} \
                 stage_bytes={stage_bytes} fallback_bytes={fallback_bytes} logical_h2d_bytes={logical} \
                 direct={} calls={k0},{k1},{v0},{v1} validated={}",
                direct as u8, validated as u8,
            );
        }
        Ok(())
    }
}

#[test]
fn stage_stats_unique_and_repeated() {
    // 12 references to 3 blocks. Two stage, the third is read five times.
    // Two further references cross the hot border and read three cells.
    let mut w = [12, 3, 5, 1, 2, 3, 0, 0, 46, 46, 368, 368];
    let row = validate(&w, 2, 3, true);
    assert!(row.valid);
    assert_eq!((row.staged, row.overflow, row.fallback_cells), (2, 1, 23));
    assert!(!validate(&w, 2, 2, true).valid);
    w[11] -= 1;
    assert!(!validate(&w, 2, 3, true).valid);
    w[6] = 1;
    assert!(!validate(&w, 2, 3, false).valid);
    let off = validate(&[12, 3, 12, 3, 0, 0, 0, 0, 0, 0, 0, 0], 0, 0, false);
    assert!(off.valid && off.overflow == 0 && off.fallback_cells == 48);
    assert!(validate(&[0; 12], 0, 0, false).valid);
}
