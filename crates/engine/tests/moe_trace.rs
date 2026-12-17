//! Full bitwise step/window diagnostic. Readbacks and pipeline logging stay out of serving builds.
#![cfg(feature = "moe-trace")]
use engine::matvec::MatVec;
use engine::moe::{MoeKernels, MoeScratch, MoeW};
use gpu::{Gpu, Heap, Staging};
use reference::{Logits, MtpState, Opts, Reference, State, Trace};

const N: usize = 2048;
const POISON: u32 = 0x7fc0dead;
const NAMES: [&str; 13] = [
    "router",
    "ids",
    "weights",
    "gate",
    "up",
    "swiglu",
    "down",
    "shared_gate",
    "shared_up",
    "shared_swiglu",
    "shared_down",
    "shared_logit",
    "combine",
];
const WIDTH: [usize; 13] = [
    256, 8, 8, 4096, 4096, 4096, 16384, 512, 512, 512, 2048, 1, 2048,
];

fn distance(a: u32, b: u32) -> String {
    let (x, y) = (f32::from_bits(a), f32::from_bits(b));
    if x.is_nan() || y.is_nan() {
        return "NaN".into();
    }
    if !x.is_finite() || !y.is_finite() {
        return "Inf".into();
    }
    let ordered = |v: u32| if v >> 31 == 0 { v | 1 << 31 } else { (!v) + 1 };
    format!(
        "abs={:e} ulp={}",
        (x as f64 - y as f64).abs(),
        ordered(a).abs_diff(ordered(b))
    )
}

#[test]
fn bit_distance() {
    assert_eq!(distance(0, 1 << 31), "abs=0e0 ulp=0");
    assert!(distance((-1f32).to_bits(), (-1f32).to_bits() + 1).ends_with("ulp=1"));
    assert_eq!(distance(POISON, 0), "NaN");
    assert_eq!(distance(f32::INFINITY.to_bits(), 0), "Inf");
}

struct Snapshot {
    data: [Vec<u32>; 13],
    pipelines: Vec<String>,
}

fn compare(b: &Snapshot, singles: &[Snapshot], case: &str) -> bool {
    let mut ok = true;
    for (c, a) in singles.iter().enumerate() {
        for (i, &n) in WIDTH.iter().enumerate() {
            let got = &b.data[i][c * n..(c + 1) * n];
            if let Some((j, (&x, &y))) =
                a.data[i]
                    .iter()
                    .zip(got)
                    .enumerate()
                    .find(|&(_, (&x, &y))| {
                        x != y
                            || if i == 1 {
                                x >= 256
                            } else {
                                !f32::from_bits(x).is_finite()
                            }
                    })
            {
                let size = match i {
                    1 | 2 => 1,
                    3..=5 => 512,
                    6 => 2048,
                    _ => n,
                };
                let slot = j / size;
                let expert = if (1..=6).contains(&i) {
                    Some((a.data[1][slot], b.data[1][8 * c + slot]))
                } else {
                    None
                };
                let err = if i == 1 {
                    "integer".into()
                } else {
                    distance(x, y)
                };
                eprintln!(
                    "{case} C={} column={c} tensor={} slot={slot} expert(step,window)={expert:?} row={} step={x:08x} window={y:08x} {err}\nstep {:?}\nwindow {:?}",
                    singles.len(),
                    NAMES[i],
                    j % size,
                    a.pipelines,
                    b.pipelines
                );
                ok = false;
                break;
            }
        }
    }
    ok
}

#[test]
#[ignore = "needs the GPU and both shards"]
fn moe_matrix() {
    let w = model::Weights::open(gguf::locate::model_path()).unwrap();
    let tok = tokenizer::Tokenizer::from_gguf(&w.model).unwrap();
    let ids = tok.encode("Eight experts answer each new token in turn.", true);
    let oracle = Reference::new(&w, Opts::default());
    let mut trunk = Trace::all();
    let o = oracle.forward(&mut State::new(&w), &ids, Logits::None, &mut trunk);
    let mut mtp = Trace::all();
    oracle.forward_mtp(
        &mut MtpState::default(),
        &ids[1..],
        &o.h_nextn[..(ids.len() - 1) * 8192],
        Logits::None,
        &mut mtp,
    );

    let g = Gpu::new().unwrap();
    let (dw, _) = engine::weights::load(&g, &w.model, 1 << 30).unwrap();
    let mut mv = MatVec::new(&g).unwrap();
    mv.trace = Some(Default::default());
    let mk = MoeKernels::new(&g).unwrap();
    let mut st = Staging::new(&g, 1 << 20).unwrap();
    let mut ar = g.arena(Heap::Bar, 2 << 20).unwrap();
    let x = ar.alloc(4 * 8192).unwrap().addr;
    let loc = WIDTH.map(|n| ar.alloc((16 * n + 16) as u64).unwrap().addr);
    let [logits, ids, wts, gate, u, h, ys, sg, su, sh, sy, sgate, out] = loc;
    let s = MoeScratch {
        logits,
        ids,
        wts,
        g: gate,
        u,
        h,
        ys,
        sg,
        su,
        sh,
        sy,
        sgate,
    };
    let base = ar.buffer.addr;
    let run = |w: &MoeW, offset: u64, cols: usize| {
        let mut r = g.record(false).unwrap();
        r.fill(
            &ar.buffer,
            logits - base,
            ar.buffer.size - (logits - base),
            POISON,
        );
        r.barrier();
        if cols == 1 && offset != 0 {
            mk.record(&mut r, &mv, w, &s, x + offset, out)
        } else {
            mk.record_cols(&mut r, &mv, w, &s, x + offset, out, cols as u32)
        }
        r.barrier_host();
        g.run(&r.finish().unwrap()).unwrap();
        let data = std::array::from_fn(|i| {
            let mut bytes = vec![0; WIDTH[i] * 16 + 16];
            g.download(&ar.buffer, loc[i] - base, &mut bytes).unwrap();
            let mut v: Vec<_> = bytes
                .chunks_exact(4)
                .map(|p| u32::from_le_bytes(p.try_into().unwrap()))
                .collect();
            assert!(
                v[cols * WIDTH[i]..].iter().all(|&b| b == POISON),
                "{} overrun C={cols}",
                NAMES[i]
            );
            v.truncate(cols * WIDTH[i]);
            v
        });
        let pipelines = mv.trace.as_ref().unwrap().take();
        Snapshot { data, pipelines }
    };
    let (mut cases, mut failures, mut changed, mut shared) = (0, 0, 0, 0);
    for l in std::iter::once(27).chain((0..=40).filter(|&i| i != 27)) {
        let weights = MoeW::from_weights(&dw, &format!("blk.{l}"));
        let trace = if l == 40 { &mtp } else { &trunk };
        println!(
            "blk.{l} gate/up/down {:?} {:?} {:?}, shared {:?} {:?} {:?}",
            weights.gate.ty,
            weights.up.ty,
            weights.down.ty,
            weights.sh_gate.ty,
            weights.sh_up.ty,
            weights.sh_down.ty
        );
        for seed in [3u32, 81, 901, 0] {
            let mut state = seed;
            let mut xs: Vec<f32> = (0..4 * N)
                .map(|_| {
                    state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                    ((state >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 4.
                })
                .collect();
            match seed {
                0 => xs.copy_from_slice(&trace.map[&format!("hc_mixed-{l}#1")][..4 * N]),
                81 => {
                    for j in 1..4 {
                        xs.copy_within(0..N, j * N)
                    }
                }
                901 => xs.copy_within(0..N, 2 * N),
                _ => {}
            }
            let bytes: Vec<_> = xs.iter().flat_map(|x| x.to_le_bytes()).collect();
            g.upload(&mut st, &ar.buffer, x - base, &bytes).unwrap();
            let singles: Vec<_> = (0..4).map(|c| run(&weights, c * 8192, 1)).collect();
            for cols in 1..=4 {
                let b = run(&weights, 0, cols);
                if seed == 3 && (l == 27 || l == 40) {
                    println!(
                        "blk.{l} C={cols} {:?} route/swiglu/combine wave=32",
                        b.pipelines
                    )
                }
                if cols > 1 {
                    if b.data[1][..8] == b.data[1][8..16] {
                        shared += 1
                    } else {
                        changed += 1
                    }
                }
                if !compare(&b, &singles[..cols], &format!("blk.{l} seed={seed}")) {
                    failures += 1
                }
                cases += 1;
            }
        }
    }
    println!(
        "{cases} windows, {changed} differing routes, {shared} repeated routes, {failures} failures"
    );
    st.destroy(&g);
    mv.destroy(&g);
    mk.destroy(&g);
    g.free(ar.buffer);
    dw.free(&g);
    assert!(changed > 0 && shared > 0);
    assert_eq!(failures, 0);
}
