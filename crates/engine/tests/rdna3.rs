//! Isolated, opt-in XTX experiments. See research/rdna3-external-review/REPORT.md.
//! No external shader is part of the production engine or built by Cargo.
use engine::matvec::{Batch, MatVec, MvArgs};
use engine::weights::{DeviceWeights, load};
use gpu::{Commands, Gpu, Heap, Recorder, Staging};
use serde_json::json;
use std::time::Instant;

fn probe(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../../target/rdna3-probes/{name}.spv",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("run tools/rdna3/prepare.py first")
}

struct Lab {
    g: Gpu,
    dw: DeviceWeights,
    buf: gpu::Buffer,
    x: u64,
    ids: u64,
    out: u64,
}
impl Lab {
    fn new() -> Self {
        let g = Gpu::new().unwrap();
        let m = gguf::Model::open(gguf::locate::model_path()).unwrap();
        let (dw, _) = load(&g, &m, 1 << 30).unwrap();
        let buf = g.buffer(Heap::Device, 64 << 20).unwrap();
        let x = buf.addr;
        let ids = x + (1 << 20);
        let out = x + (2 << 20);
        let mut st = Staging::new(&g, 1 << 20).unwrap();
        let mut seed = 3u32;
        let v: Vec<_> = (0..4 * 8192)
            .flat_map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                ((seed >> 8) as f32 / 8388608.0 - 1.0).to_le_bytes()
            })
            .collect();
        g.upload(&mut st, &buf, 0, &v).unwrap();
        let idx: Vec<_> = (0..40 * 32u32)
            .flat_map(|i| ((i * 37) % 256).to_le_bytes())
            .collect();
        g.upload(&mut st, &buf, ids - x, &idx).unwrap();
        st.flush(&g).unwrap();
        st.destroy(&g);
        Self {
            g,
            dw,
            buf,
            x,
            ids,
            out,
        }
    }

    fn finish(self) {
        self.dw.free(&self.g);
        self.g.free(self.buf);
    }

    fn measure(&self, case: &str, n: usize, record: impl Fn(&mut Recorder<'_>, bool)) {
        let g = &self.g;
        let make = |trial| {
            let mut r = g.record_span().unwrap();
            record(&mut r, trial);
            r.barrier();
            r.finish().unwrap()
        };
        let (a, b) = (make(false), make(true));
        let read = |cmd: &Commands<'_>| {
            let offset = self.out - self.x;
            let mut out = vec![0u8; n * 4];
            self.buf.check("probe", offset, n as u64 * 4);
            g.once(|r| {
                r.fill(&self.buf, offset, n as u64 * 4, 0x7fc0dead);
                r.barrier()
            })
            .unwrap();
            g.run(cmd).unwrap();
            g.download(&self.buf, offset, &mut out).unwrap();
            let bits: Vec<_> = out
                .chunks_exact(4)
                .map(|p| u32::from_le_bytes(p.try_into().unwrap()))
                .collect();
            assert!(
                bits.iter().all(|&b| f32::from_bits(b).is_finite()),
                "{case}: non-finite or unwritten"
            );
            bits
        };
        let (ref_bits, trial_bits) = (read(&a), read(&b));
        let diffs = ref_bits
            .iter()
            .zip(&trial_bits)
            .filter(|(x, y)| x != y)
            .count();
        if case.starts_with("router") {
            for (i, (x, y)) in ref_bits.chunks(32).zip(trial_bits.chunks(32)).enumerate() {
                println!(
                    "router {case} segment={i} mismatches per row {:?}",
                    x.chunks(8)
                        .zip(y.chunks(8))
                        .map(|(a, b)| a.iter().zip(b).filter(|(l, r)| l != r).count())
                        .collect::<Vec<_>>()
                );
            }
        }
        let sample = |cmd: &Commands<'_>| {
            let t = Instant::now();
            let gpu = g.run(cmd).unwrap().unwrap().total_us;
            [gpu, t.elapsed().as_secs_f64() * 1e6]
        };
        let start = Instant::now();
        while start.elapsed().as_secs_f64() < 1.0 {
            sample(&a);
            sample(&b);
        }
        let samples: Vec<_> = (0..7)
            .map(|_| [sample(&a), sample(&b), sample(&a)])
            .collect();
        assert_eq!(read(&a), ref_bits, "unstable baseline");
        assert_eq!(read(&b), trial_bits, "unstable trial");
        println!(
            "RESULT {}",
            json!({"case":case,"words":n,"different":diffs,
            "dispatches":[a.dispatches(),b.dispatches()],"aba_us":samples})
        );
    }

    fn rows(&self, shape: &str, cols: u32) {
        let g = &self.g;
        let (name, k, rows, choices, slots) = match shape {
            "q5" => ("attn_qkv_gate", 2048, 12288, [60, 68, 76], 1),
            "iq4" => ("ffn_gate_exps", 2048, 512, [28, 36, 40], cols * 8),
            "q4" => ("ffn_down_exps", 512, 2048, [48, 80, 96], cols * 8),
            "q6" => ("output", 2048, 248320, [16, 60, 64], 1),
            _ => panic!(),
        };
        let layers: Vec<_> = if shape == "q6" {
            vec![self.dw.get("output.weight").unwrap()]
        } else {
            (0..40)
                .filter_map(|l| self.dw.get(&format!("blk.{l}.{name}.weight")))
                .collect()
        };
        assert!(!layers.is_empty());
        let mv = MatVec::new(g).unwrap();
        let head = (shape == "q6").then(|| {
            g.kernel("mvd_q6_k", &probe("mvd_q6_k"), 32, &[cols, 64])
                .unwrap()
        });
        for rpg in choices {
            let mut alt = MatVec::new(g).unwrap();
            match shape {
                "q5" => alt.shapes.mvd_rpg = rpg,
                "iq4" => alt.shapes.mvr_rpg[0] = rpg,
                "q4" => alt.shapes.mvr_rpg[1] = rpg,
                _ => {}
            }
            alt.shapes.check();
            let size = rows * slots.max(cols);
            self.measure(
                &format!("{shape}-c{cols}-r{rpg}"),
                size as usize * layers.len(),
                |r, trial| {
                    for (i, w) in layers.iter().enumerate() {
                        let y = self.out + 4 * i as u64 * size as u64;
                        if trial && let Some(h) = &head {
                            r.dispatch(
                                h,
                                [rows.div_ceil(rpg), 1, 1],
                                &MvArgs {
                                    w: w.addr,
                                    x: self.x,
                                    y,
                                    row_bytes: w.ty.row_bytes(k) as u32,
                                    units: 128,
                                    rows,
                                    x_div: 1,
                                    ids: 0,
                                    w_stride: 0,
                                    x_stride: 0,
                                    y_stride: 0,
                                    x_col: k as u32,
                                    y_col: rows,
                                },
                            );
                        } else {
                            let bt = if slots == 1 {
                                Batch::cols(cols, k as u32, rows)
                            } else {
                                Batch {
                                    slots,
                                    expert_cols: cols,
                                    ids: self.ids + i as u64 * 128,
                                    w_stride: w.bytes / 256,
                                    x_stride: k as u32,
                                    x_div: if shape == "iq4" { 8 } else { 1 },
                                    y_stride: rows,
                                    ..Batch::ONE
                                }
                            };
                            let m = if trial { &alt } else { &mv };
                            m.record_batch(r, w.ty, w.addr, k, rows, self.x, y, &bt);
                        }
                        r.barrier();
                    }
                },
            );
            alt.destroy(g);
        }
        if let Some(h) = head {
            g.destroy_kernel(h)
        }
        mv.destroy(g);
    }
}

#[test]
#[ignore = "One REVIEW_SHAPE per fresh XTX process. Q6 requires validated probe shaders."]
fn rows() {
    let lab = Lab::new();
    let shape = std::env::var("REVIEW_SHAPE").unwrap();
    for cols in 1..=4 {
        lab.rows(&shape, cols)
    }
    lab.finish();
}

// All push blocks below consist of 64-bit addresses followed by pairs of 32-bit scalars.
#[repr(transparent)]
#[derive(Clone, Copy)]
struct Push<const N: usize>([u64; N]);
unsafe impl<const N: usize> gpu::Args for Push<N> {}
fn pair(lo: u32, hi: u32) -> u64 {
    lo as u64 | (hi as u64) << 32
}

use engine::moe::MoeW;
use gpu::kernels;
#[test]
#[ignore = "requires validated probe shaders"]
fn shared() {
    let lab = Lab::new();
    let g = &lab.g;
    let mv = MatVec::new(g).unwrap();
    let act = g.kernel("swiglu", kernels::SWIGLU, 32, &[]).unwrap();
    let gate = lab.x + (1 << 18);
    let up = gate + (1 << 16);
    for c in 1..=4 {
        let k = g.kernel("shared", &probe("mvd_q8_0_gu"), 32, &[c]).unwrap();
        lab.measure(&format!("shared-c{c}"), 40 * 512 * c as usize, |r, b| {
            for i in 0..40 {
                let w = MoeW::from_weights(&lab.dw, &format!("blk.{i}"));
                assert_eq!(
                    (w.sh_gate.ty, w.sh_up.ty),
                    (gguf::GgmlType::Q8_0, gguf::GgmlType::Q8_0)
                );
                let out = lab.out + 2048 * i * c as u64;
                if b {
                    r.dispatch(
                        &k,
                        [64, 1, 1],
                        &Push([
                            w.sh_gate.addr,
                            w.sh_up.addr,
                            lab.x,
                            out,
                            pair(2176, 512),
                            pair(2048, 512),
                        ]),
                    );
                } else {
                    for (m, y) in [(w.sh_gate, gate), (w.sh_up, up)] {
                        mv.record_batch(
                            r,
                            m.ty,
                            m.addr,
                            2048,
                            512,
                            lab.x,
                            y,
                            &Batch::cols(c, 2048, 512),
                        );
                    }
                    r.barrier();
                    r.dispatch(&act, [c * 2, 1, 1], &Push([gate, up, out, c as u64 * 512]));
                }
                r.barrier();
            }
        });
        g.destroy_kernel(k);
    }
    mv.destroy(g);
    g.destroy_kernel(act);
    lab.finish();
}

#[test]
#[ignore = "requires validated probe shaders"]
fn router() {
    let lab = Lab::new();
    let g = &lab.g;
    let mv = MatVec::new(g).unwrap();
    let a = g.kernel("route", kernels::MOE_ROUTE, 32, &[]).unwrap();
    let b = g.kernel("fast", &probe("moe_route_fast"), 32, &[]).unwrap();
    let w = MoeW::from_weights(&lab.dw, "blk.27");
    let logits = lab.x + (1 << 18);
    let v: Vec<_> = (0..256 * 4u32)
        .flat_map(|j| {
            let i = j % 256;
            match j / 256 {
                0 => 0f32,
                1 => f32::from_bits(1f32.to_bits() + i % 17),
                2 => ((i * 73) % 29) as f32 * 0.091,
                _ => ((i * 179) % 251) as f32 * 0.048 - 6.0,
            }
            .to_le_bytes()
        })
        .collect();
    let mut st = Staging::new(g, 1 << 20).unwrap();
    g.upload(&mut st, &lab.buf, logits - lab.x, &v).unwrap();
    st.flush(g).unwrap();
    st.destroy(g);
    for fused in [false, true] {
        lab.measure(
            if fused { "router-gate" } else { "router-only" },
            64 + 4 * usize::from(fused),
            |r, trial| {
                let ids = lab.out;
                let wts = ids + 128;
                let sg = wts + 128;
                for _ in 0..80 {
                    if trial {
                        let gate = if fused { w.sh_gate_inp.addr } else { 0 };
                        r.dispatch(&b, [4, 1, 1], &Push([logits, ids, wts, gate, lab.x, sg]));
                    } else {
                        if fused {
                            mv.record_batch(
                                r,
                                w.sh_gate_inp.ty,
                                w.sh_gate_inp.addr,
                                2048,
                                1,
                                lab.x,
                                sg,
                                &Batch::cols(4, 2048, 1),
                            );
                        }
                        r.dispatch(&a, [4, 1, 1], &Push([logits, ids, wts]));
                    }
                    r.barrier();
                }
            },
        );
    }
    mv.destroy(g);
    g.destroy_kernel(a);
    g.destroy_kernel(b);
    lab.finish();
}

#[test]
#[ignore = "requires validated probe shaders"]
fn hc() {
    let lab = Lab::new();
    let g = &lab.g;
    for c in 1..=4 {
        let a = g
            .kernel("hc", kernels::HC_DOWN_Q8_0, 32, &[32, c, 4])
            .unwrap();
        let b = g
            .kernel("hc_fast", &probe("hc_down_q8_0_fast"), 32, &[32, c, 4, 0])
            .unwrap();
        lab.measure(&format!("hc-c{c}"), 40 * 264 * c as usize, |r, trial| {
            for i in 0..40 {
                let w = engine::hc::MixerW::from_weights(&lab.dw, &format!("blk.{i}.hc_ffn"));
                assert_eq!(w.down_ty, gguf::GgmlType::Q8_0);
                let out = lab.out + 1056 * i * c as u64;
                r.dispatch(
                    if trial { &b } else { &a },
                    [65, 1, 1],
                    &Push([
                        lab.x,
                        lab.x,
                        lab.x,
                        w.norm,
                        w.down,
                        0,
                        0,
                        out,
                        pair(8704, 128),
                        pair(260, 1e-6f32.to_bits()),
                    ]),
                );
                r.barrier();
            }
        });
        g.destroy_kernel(a);
        g.destroy_kernel(b);
    }
    lab.finish();
}

#[test]
#[ignore = "requires validated probe shaders"]
fn gdn() {
    let lab = Lab::new();
    let g = &lab.g;
    let a = g.kernel("delta", kernels::GDN_DELTA_WIN, 32, &[]).unwrap();
    let grid = g
        .kernel("grid", kernels::XP_GDN_DELTA_WIN, 32, &[128, 4])
        .unwrap();
    let b = g
        .kernel("preload", &probe("gdn_delta_win_fast"), 32, &[])
        .unwrap();
    let s = lab.x + (4 << 20);
    let step = lab.x + (1 << 18);
    g.once(|r| {
        r.fill(&lab.buf, step - lab.x, 16, 0);
        r.fill(&lab.buf, s - lab.x, 30 << 21, 0.015625f32.to_bits());
        r.barrier();
    })
    .unwrap();
    let layers: Vec<_> = (0..40)
        .filter(|i| i % 4 != 3)
        .map(|i| engine::gdn::GdnW::from_weights(&lab.dw, i))
        .collect();
    for c in 1..=4 {
        for (name, k1, k2, x1) in [("grid", &a, &grid, 4), ("preload", &grid, &b, 8)] {
            lab.measure(&format!("gdn-{name}-c{c}"), 30 * 4096 * c, |r, trial| {
                for (i, w) in layers.iter().enumerate() {
                    let out = lab.out + 16384 * (i * c) as u64;
                    r.dispatch(
                        if trial { k2 } else { k1 },
                        [if trial { 8 } else { x1 }, 32, 1],
                        &Push([
                            s + ((i as u64) << 21),
                            step,
                            lab.x,
                            lab.x,
                            lab.x,
                            lab.x,
                            w.dt_bias,
                            w.a,
                            out,
                            c as u64,
                        ]),
                    );
                    r.barrier();
                }
            });
        }
    }
    g.destroy_kernel(a);
    g.destroy_kernel(grid);
    g.destroy_kernel(b);
    lab.finish();
}
