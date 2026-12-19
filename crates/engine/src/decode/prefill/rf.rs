//! Diagnostic timing for the actual server prefill. RF phases are disjoint,
//! cover a full command buffer and can include waits on prior work. Detail
//! additionally samples every dispatch, transfer and the final close stamp.
//! Both use the submission's own fence, never a second submission.

use super::*;
use gpu::roofline::{Event, Trace};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::OnceLock;

pub(super) mod experts;
pub(super) use experts::{capture_ids, finish_first};

enum Mode {
    Off,
    Span,
    Detail(Option<Vec<u32>>),
}

fn parse(mode: &str, at: Option<&str>) -> std::result::Result<Mode, String> {
    match mode {
        "" | "0" => Ok(Mode::Off),
        "span" => Ok(Mode::Span),
        "detail" => {
            let Some(at) = at else {
                return Ok(Mode::Detail(None));
            };
            let mut selected = Vec::new();
            for s in at.split(',') {
                let Some(pos) = s.trim().parse::<u32>().ok().filter(|v| *v < 1_048_576) else {
                    return Err(format!(
                        "PF_RF_AT expects comma-separated chunk starts, got {s:?}"
                    ));
                };
                if selected.contains(&pos) {
                    return Err(format!("duplicate PF_RF_AT position {pos}"));
                }
                selected.push(pos);
            }
            Ok(Mode::Detail(Some(selected)))
        }
        _ => Err("PF_RF expects 0, span or detail".into()),
    }
}

fn sample(pos: u32, chunk: u32, hot: Option<u32>) -> bool {
    let at = |depth: u32| depth / chunk * chunk;
    let around = |depth| pos == at(depth) || pos.checked_add(chunk) == Some(at(depth));
    [0, chunk, 32768, 249978].into_iter().any(|d| pos == at(d))
        || hot.is_some_and(around)
        || [131072, 262144, 393216, 500000].into_iter().any(around)
}

/// None leaves the normal recorder alone. PF_RF_AT replaces the default
/// detail sample with exact chunk starts. Unselected chunks remain untimed.
pub(super) fn selected(pos: u32, hot: Option<u32>) -> Result<Option<bool>> {
    if !trace::on() {
        return Ok(None);
    }
    static MODE: OnceLock<std::result::Result<Mode, String>> = OnceLock::new();
    let mode = MODE.get_or_init(|| {
        parse(
            &std::env::var("PF_RF").unwrap_or_default(),
            std::env::var("PF_RF_AT").ok().as_deref(),
        )
    });
    match mode {
        Ok(Mode::Off) => Ok(None),
        Ok(Mode::Span) => Ok(Some(false)),
        Ok(Mode::Detail(at)) => Ok(at
            .as_ref()
            .map_or_else(|| sample(pos, pf_max(), hot), |v| v.contains(&pos))
            .then_some(true)),
        Err(e) => Err(gpu::Error::Missing(e.clone())),
    }
}

#[derive(Default)]
struct Phase {
    ns: u64,
    barriers: usize,
    dispatches: usize,
    ranges: usize,
}

fn csv(values: &[u32]) -> String {
    if values.is_empty() {
        return "-".into();
    }
    let mut out = String::new();
    for &v in values {
        if !out.is_empty() {
            out.push(',');
        }
        write!(&mut out, "{v}").unwrap();
    }
    out
}

#[derive(Clone, Copy, Default)]
struct Packing {
    dense_split: bool,
    expert_split: bool,
}

impl Packing {
    // All dense packs use Gemm::record_pack. Only the routed activation
    // uses record_pack_as and can have a different split in dense mode.
    fn planes(self, name: &str, phase: &str) -> u32 {
        if name == "pf_moe_gather" || (name == "pack16" && phase == "moe_gate_up") {
            1 + u32::from(self.expert_split)
        } else if name.starts_with("dq_") || name == "pack16" {
            1 + u32::from(self.dense_split)
        } else {
            0
        }
    }
}

fn detail_line(
    out: &mut String,
    pos: u32,
    (i, event): (usize, &Event),
    packing: Packing,
    role: &str,
    ns: u64,
    barriers: usize,
) {
    let (wave, spec, local, shader) = match &event.shader {
        None => (0, "-".to_owned(), [0; 3], 0),
        Some(s) => (s.wave, csv(&s.spec), s.local, s.id),
    };
    let [x, y, z] = event.grid;
    let [a, b, c] = local;
    let [m, n, k] = event.mnk;
    let layer = event.layer;
    let phase = event.phase;
    let name = event.name;
    let bytes = event.bytes;
    let planes = packing.planes(name, phase);
    let dispatches = event.dispatches;
    writeln!(
        out,
        "pf_trace rf_op pos={pos} i={i} layer={layer} phase={phase} name={name} role={role} \
         grid={x},{y},{z} wave={wave} spec={spec} shader={shader:016x} gpu_ns={ns} barriers={barriers} \
         local={a},{b},{c} mnk={m},{n},{k} bytes={bytes} dispatches={dispatches} planes={planes}"
    ).unwrap();
}

// Round cumulative boundaries to integer nanoseconds. Internal fractional
// ticks then cannot accumulate a discrepancy between groups and total.
fn summarize(
    pos: u32,
    events: &[Event],
    detail: Option<Packing>,
    timing: &gpu::Timings,
    out: &mut String,
) -> Result<BTreeMap<&'static str, Phase>> {
    let mut phases = BTreeMap::<_, Phase>::new();
    if !timing.total_us.is_finite() || timing.total_us <= 0.0 {
        return Err(gpu::Error::Missing("invalid RF submission span".into()));
    }
    if events.len() != timing.each.len() || events.len() != timing.barriers.len() {
        return Err(gpu::Error::Missing(
            "RF event/timestamp count mismatch".into(),
        ));
    }
    let mut sum = 0.;
    let mut prior = 0;
    for (i, e) in events.iter().enumerate() {
        let (role, us) = timing.each[i];
        if !us.is_finite() || us < 0. {
            return Err(gpu::Error::Missing("invalid RF operation span".into()));
        }
        let barriers = timing.barriers[i];
        sum += us * 1000.;
        let end = if i + 1 == events.len() {
            (timing.total_us * 1000.).round() as u64
        } else {
            sum.round() as u64
        };
        let ns = end
            .checked_sub(prior)
            .ok_or_else(|| gpu::Error::Missing("non-monotone RF timestamps".into()))?;
        prior = end;
        let p = phases.entry(e.phase).or_default();
        p.ns += ns;
        p.barriers += barriers;
        p.dispatches += e.dispatches;
        p.ranges += 1;
        if let Some(packing) = detail {
            detail_line(out, pos, (i, e), packing, role, ns, barriers);
        }
    }
    if (sum - timing.total_us * 1000.).abs() > 1. {
        return Err(gpu::Error::Missing(
            "RF intervals do not cover submission".into(),
        ));
    }
    Ok(phases)
}

pub(super) fn kv_phases(
    pos: u32,
    group: usize,
    pf: &Prefill,
    rf: &Trace,
    timing: &gpu::Timings,
) -> Result<()> {
    let packing = rf.detail.then_some(Packing {
        dense_split: pf.gemm.split,
        expert_split: pf.exp_split,
    });
    let mut detail = String::new();
    let phases = summarize(pos, &rf.events, packing, timing, &mut detail)?;
    if phases.values().map(|p| p.dispatches).sum::<usize>() != rf.dispatches
        || phases.values().map(|p| p.barriers).sum::<usize>() != rf.barriers
    {
        return Err(gpu::Error::Missing("invalid KV trace totals".into()));
    }
    for (name, p) in phases {
        eprintln!(
            "kv_phase {pos} {group} {name} {} {} {} {}",
            p.ns, p.dispatches, p.barriers, p.ranges
        );
    }
    eprint!("{detail}");
    Ok(())
}

fn round_buffer_bytes(s: &AttnS) -> u64 {
    // Scores and partials share the same allocation. Q and IQ follow it
    // before the selections, so measuring to sel includes both query arrays.
    s.q - s.score
}

impl Decoder<'_> {
    pub(super) fn rf_emit(
        &self,
        pos: u32,
        n: u32,
        rf: &Trace,
        t: &gpu::Timings,
        stamp_s: f64,
        upload_s: f64,
    ) -> Result<()> {
        let mut lines = String::new();
        let pf = self.pf.as_ref().unwrap();
        let packing = rf.detail.then_some(Packing {
            dense_split: pf.gemm.split,
            expert_split: pf.exp_split,
        });
        let phases = summarize(pos, &rf.events, packing, t, &mut lines)?;
        let gpu_ns = (t.total_us * 1000.).round() as u64;
        let dispatches = phases.values().map(|p| p.dispatches).sum::<usize>();
        let barriers = phases.values().map(|p| p.barriers).sum::<usize>();
        if dispatches != rf.dispatches || barriers != rf.barriers {
            return Err(gpu::Error::Missing(
                "RF command counts differ from recorder".into(),
            ));
        }
        let chunk = pf_max();
        let ctx = self.ctx;
        let hot = self.kv_hot().unwrap_or(ctx);
        let family_bytes = pf.a.fam_bytes;
        let (s, attention_bytes) = attn_s(pf.a.fam, chunk.into(), ctx, hot < ctx);
        let round_bytes = round_buffer_bytes(&s);
        let map_bytes = pf.a.stage.map_or(0, |st| st.map_bytes);
        let slots = pf.a.stage.filter(|_| pf.stage_on).map_or(0, |st| st.slots);
        let score_bytes = u64::from(ctx / 4) * 4 * u64::from(ATT_ROUND);
        let mode = if rf.detail { "detail" } else { "span" };
        let pad = n.next_multiple_of(ATT_ROUND);
        let queries = t.each.len() + 1;
        let queue = self.gpu.queue_family;
        let bits = self.gpu.ts_valid_bits;
        let period_ns = self.gpu.ts_period_ns;
        let format = prefill_format().name();
        let upload_bytes = 4 * u64::from(pad) * 2048;
        eprintln!(
            "pf_trace rf pos={pos} n={n} pad={pad} mode={mode} gpu_ns={gpu_ns} dispatches={dispatches} \
             barriers={barriers} queries={queries} queue={queue} bits={bits} period_ns={period_ns} \
             mask=ALL_COMMANDS stamp_us={:.3} available=1 family_bytes={family_bytes} \
             attention_bytes={attention_bytes} map_bytes={map_bytes} slots={slots} round_bytes={round_bytes} \
             score_bytes={score_bytes} ctx={ctx} hot={hot} chunk={chunk} format={format} \
             bar_write_us={:.3} ple_bytes={upload_bytes} host_barriers=1",
            stamp_s * 1e6,
            upload_s * 1e6,
        );
        for (phase, p) in phases {
            writeln!(
                lines,
                "pf_trace rf_phase pos={pos} phase={phase} gpu_ns={} dispatches={} barriers={} ranges={}",
                p.ns, p.dispatches, p.barriers, p.ranges
            ).unwrap();
        }
        if rf.detail {
            experts::emit(self.gpu, pf, pos, n, &mut lines)?;
        }
        eprintln!("{}", lines.trim_end());
        Ok(())
    }
}

#[test]
fn rf_round_buffer_excludes_queries() {
    // Partials dominate at 512K, scores at 768K and 1M.
    for (ctx, bytes) in [
        (524288, 34_873_344),
        (786432, 48 << 20),
        (1048576, 64 << 20),
    ] {
        for tiered in [false, true] {
            let (s, _) = attn_s(256, 2048, ctx, tiered);
            assert_eq!(s.score, s.part);
            assert_eq!(round_buffer_bytes(&s), bytes);
        }
    }
}

#[test]
fn rf_samples_absolute_switches_and_last_chunk() {
    let selected = (0..500000)
        .step_by(2048)
        .filter(|&p| sample(p, 2048, Some(90112)))
        .collect::<Vec<_>>();
    assert_eq!(
        selected,
        [
            0, 2048, 32768, 88064, 90112, 129024, 131072, 249856, 260096, 262144, 391168, 393216,
            497664, 499712
        ]
    );
    assert!(matches!(parse("span", None), Ok(Mode::Span)));
    assert!(matches!(parse("detail",Some("0,723")),Ok(Mode::Detail(Some(v))) if v==[0,723]));
    for bad in ["", "9,9", "-1", "1048576", "2,"] {
        assert!(parse("detail", Some(bad)).is_err());
    }
}

#[test]
fn rf_submission_rounding_and_partial_coverage() {
    let events = [
        Event {
            phase: "score",
            dispatches: 1,
            ..Default::default()
        },
        Event {
            phase: "topk",
            dispatches: 2,
            ..Default::default()
        },
        Event {
            phase: "score",
            dispatches: 1,
            ..Default::default()
        },
    ];
    let mut timings = gpu::Timings {
        total_us: 3.0012,
        each: vec![("score", 1.0004), ("topk", 1.0004), ("score", 1.0004)],
        barriers: vec![0, 2, 1],
    };
    let mut log = String::new();
    let phases = summarize(0, &events, None, &timings, &mut log).unwrap();
    assert!(log.is_empty());
    assert_eq!(phases["score"].dispatches, 2);
    assert_eq!(phases["topk"].barriers, 2);
    assert_eq!(phases["score"].ranges, 2);
    assert_eq!(phases["score"].ns + phases["topk"].ns, 3001);
    assert!(
        summarize(
            0,
            &events[1..],
            Some(Packing::default()),
            &timings,
            &mut log
        )
        .is_err()
    );
    timings.each[0].1 = -1.;
    assert!(summarize(0, &events, None, &timings, &mut log).is_err());
    timings.each[0].1 = 0.;
    assert!(summarize(0, &events, None, &timings, &mut log).is_err());
}

#[test]
fn rf_dense_and_expert_planes_are_distinct() {
    let packing = Packing {
        dense_split: false,
        expert_split: true,
    };
    assert_eq!(packing.planes("pf_moe_gather", "moe_gather"), 2);
    assert_eq!(packing.planes("pack16", "moe_gate_up"), 2);
    assert_eq!(packing.planes("pack16", "moe_shared"), 1);
    assert_eq!(packing.planes("dq_q4_k", "gdn_decode"), 1);
    assert_eq!(packing.planes("gemm_f16", "gdn_projection"), 0);
}
