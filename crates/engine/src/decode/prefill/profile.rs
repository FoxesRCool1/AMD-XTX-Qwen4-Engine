//! Optional GPU range timestamps for the DC3 experiment. Results are collected
//! only after the existing submission fence. A kernel timestamp can serialize
//! execution, so never compare these wall times with regular TTFT results.
use super::trace;
use std::sync::OnceLock;

pub(super) fn enabled() -> bool {
    static PROFILE: OnceLock<bool> = OnceLock::new();
    trace::on() && *PROFILE.get_or_init(|| std::env::var("PF_DC3_TIMING").is_ok_and(|v| v == "1"))
}

#[derive(Default)]
struct Layer {
    us: [f64; 6],
    calls: [u32; 6],
}

fn collect(t: &gpu::Timings) -> Vec<Layer> {
    let mut layers = Vec::<Layer>::new();
    for &(label, us) in &t.each {
        let i = match label {
            "dc3_layer" => {
                layers.push(Layer::default());
                continue;
            }
            "dc3_stage" => 0,
            "pf_attn_pair" => 1,
            "pf_attn_independent" => 2,
            "dc3_score" => 3,
            "dc3_topk" => 4,
            "pf_attn_causal" => 5,
            _ => continue,
        };
        if let Some(v) = layers.last_mut() {
            v.us[i] += us;
            v.calls[i] += 1;
        }
    }
    layers
}

pub(super) fn emit(t: &gpu::Timings, pos: u32, n: u32) {
    for (i, v) in collect(t).into_iter().enumerate() {
        let [stage, pair, independent, score, topk, causal] = v.us;
        let [ns, np, ni, nc, nt, na] = v.calls;
        let layer = 4 * i + 3;
        let total = t.total_us;
        eprintln!(
            "pf_trace dc3 pos={pos} n={n} layer={layer} stage_us={stage:.3} pair_us={pair:.3} \
             independent_us={independent:.3} score_us={score:.3} topk_us={topk:.3} \
             causal_us={causal:.3} calls={ns},{np},{ni},{nc},{nt},{na} chunk_us={total:.3}"
        );
    }
}

#[test]
fn separate_stage_score_topk_and_attention_dispatches() {
    let t = gpu::Timings {
        total_us: 95.0,
        each: vec![
            ("dc3_layer", 10.0),
            ("dc3_start", 2.0),
            ("dc3_score", 3.0),
            ("dc3_topk", 4.0),
            ("dc3_start", 5.0),
            ("pf_attn_pair", 6.0),
            ("dc3_layer", 7.0),
            ("dc3_stage", 8.0),
            ("pf_attn_independent", 9.0),
            ("dc3_score", 10.0),
            ("dc3_score", 11.0),
            ("span", 20.0),
        ],
        barriers: vec![],
    };
    let rows = collect(&t);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].us, [0.0, 6.0, 0.0, 3.0, 4.0, 0.0]);
    assert_eq!(rows[1].us, [8.0, 0.0, 9.0, 21.0, 0.0, 0.0]);
    assert_eq!(rows[1].calls, [1, 0, 1, 2, 0, 0]);
}
