//! CPU-only controlled substitutions on frozen llama.cpp layer 3 activations.
//! See the LQ4 report. All perturbations start from the same input tensors.
use rayon::prelude::*;
use reference::{dump, ops};
use std::path::Path;

#[path = "lq4/attn.rs"]
mod attn;
const N: usize = 4096;

struct Capture<'a>(&'a Path);
impl Capture<'_> {
    fn read(&self, name: &str, id: usize, width: usize) -> Vec<f32> {
        let t = dump::read(self.0.join(format!("{name}-3#{id}.bin"))).unwrap();
        assert_eq!(t.f.len(), N * width, "{name}");
        assert!(t.f.iter().all(|v| v.is_finite()));
        t.f
    }
}
fn compare(label: &str, x: &[f32], y: &[f32]) {
    assert_eq!(x.len(), y.len());
    let changed = x.iter().zip(y).filter(|(a, b)| a != b).count();
    println!("{label} changed {changed}/{} {}", x.len(), dump::diff(x, y));
}

// Approximate a 32-lane tree. Actual subgroupAdd order is driver dependent.
fn tree_norm(x: &[f32], gamma: &[f32], eps: f32) -> Vec<f32> {
    let ss = x
        .chunks_exact(32)
        .map(|row| {
            let mut lane = [0f32; 32];
            for (z, v) in lane.iter_mut().zip(row) {
                *z = v * v;
            }
            for step in [16, 8, 4, 2, 1] {
                for i in 0..step {
                    lane[i] += lane[i + step];
                }
            }
            lane[0]
        })
        .sum::<f32>();
    let inv = 1.0 / (ss / x.len() as f32 + eps).sqrt();
    x.iter().zip(gamma).map(|(v, g)| v * inv * g).collect()
}

fn rotate(x: &mut [f32], pos: usize, base: f32, fused: bool) {
    let table = ops::rope_cache(pos as f32, 64, base);
    if fused {
        for (i, (c, s)) in table.into_iter().enumerate() {
            let (a, b) = (x[i], x[i + 32]);
            x[i] = a.mul_add(c, -b * s);
            x[i + 32] = a.mul_add(s, b * c);
        }
    } else {
        ops::rope_apply(x, &table);
    }
}

fn pools(raw: &[f32], g: &[f32], eps: f32, base: f32, variant: &str) -> Vec<f32> {
    let mut keys = Vec::new();
    for (b, block) in raw.chunks_exact(512).enumerate() {
        let mut mean = [0f32; 128];
        for row in block.chunks_exact(128) {
            let mut k: Vec<_> = row.iter().copied().map(ops::round_f16).collect();
            if variant == "norm-first" {
                k = ops::rms_norm(&k, Some(g), eps);
            }
            for (m, x) in mean.iter_mut().zip(k) {
                *m += x * 0.25;
            }
        }
        let mut p = match variant {
            "norm-first" => mean.to_vec(),
            "tree" => tree_norm(&mean, g, eps),
            _ => ops::rms_norm(&mean, Some(g), eps),
        };
        rotate(
            &mut p,
            4 * b + if variant == "last" { 3 } else { 0 },
            base,
            variant == "fma",
        );
        keys.extend(p);
    }
    keys
}

fn top(s: &[f32], k: usize) -> Vec<usize> {
    let mut ids: Vec<_> = (0..s.len()).collect();
    let cmp = |&a: &usize, &b: &usize| s[b].partial_cmp(&s[a]).unwrap().then(a.cmp(&b));
    if s.len() > k {
        ids.select_nth_unstable_by(k, cmp);
        ids.truncate(k);
    }
    ids.sort_unstable_by(cmp);
    ids
}
fn sorted(mut ids: Vec<usize>) -> Vec<usize> {
    ids.sort_unstable();
    ids
}
fn score(q: &[f32], key: &[f32]) -> f32 {
    q.chunks_exact(128)
        .map(|h| ops::dot(h, key).max(0.0))
        .sum::<f32>()
        * (1.0 / 128f32.sqrt())
}

fn selection(cap: &Capture, variants: &[Vec<f32>]) -> Vec<Vec<usize>> {
    let q = cap.read("indexer_q", 0, 512);
    let logged = cap.read("indexer_top_k", 0, 512);
    let scores = dump::read(cap.0.join("indexer_score-3#0.bin")).unwrap();
    let stride = scores.ne[0] as usize;
    assert_eq!(stride * N, scores.f.len());
    let recorded: Vec<_> = (0..N)
        .map(|t| {
            let n = (t + 1) / 4;
            if n <= 512 {
                return (0..n).collect();
            }
            let ids = sorted(
                logged[512 * t..512 * (t + 1)]
                    .iter()
                    .map(|&x| x as usize)
                    .collect(),
            );
            assert!(ids.windows(2).all(|p| p[0] < p[1]) && ids[511] < n);
            ids
        })
        .collect();
    let eligible = 2051..N; // first token with 513 closed blocks
    let mut ties = 0;
    let mut miss = 0;
    for t in eligible.clone() {
        let s = &scores.f[t * stride..t * stride + (t + 1) / 4];
        assert!(s.iter().all(|v| v.is_finite()));
        let mut ids = top(s, 513);
        ties += usize::from(s[ids[511]] == s[ids[512]]);
        ids.pop();
        miss += usize::from(sorted(ids) != recorded[t]);
    }
    println!(
        "recorded top512 rows {} boundary ties {ties} set mismatches {miss}",
        eligible.len()
    );
    let mut baseline = vec![];
    let mut original = vec![];
    for (i, p) in variants.iter().enumerate() {
        let keys: Vec<_> = p.iter().copied().map(ops::round_f16).collect();
        if i != 0 && keys == baseline {
            println!("pool {i} identical stored keys");
            continue;
        }
        if i == 0 {
            baseline = keys.clone();
        }
        let rows: Vec<_> = eligible
            .clone()
            .into_par_iter()
            .map(|t| {
                let iq = &q[t * 512..(t + 1) * 512];
                let sc: Vec<_> = keys
                    .chunks_exact(128)
                    .take((t + 1) / 4)
                    .map(|k| score(iq, k))
                    .collect();
                sorted(top(&sc, 512))
            })
            .collect();
        let mismatches = rows
            .iter()
            .zip(&recorded[eligible.clone()])
            .filter(|(a, b)| a != b)
            .count();
        if i == 0 {
            original = rows.clone();
        }
        let changed = rows.iter().zip(&original).filter(|(a, b)| a != b).count();
        let first = rows
            .iter()
            .zip(&recorded[eligible.clone()])
            .position(|(a, b)| a != b)
            .map(|p| p + eligible.start);
        let fp16 = keys.iter().zip(&baseline).filter(|(a, b)| a != b).count();
        println!(
            "pool {i} stored words vs split {fp16} changed sets vs split {changed} vs recorded {mismatches} first {first:?}"
        );
    }
    recorded
}

fn router(cap: &Capture) {
    let logits = cap.read("ffn_moe_logits", 0, 256);
    let probs = cap.read("ffn_moe_probs", 0, 256);
    let ids = cap.read("ffn_moe_topk", 0, 8);
    let (mut order, mut set, mut ties, mut narrow) = (0, 0, 0, 0);
    let mut host = vec![];
    let mut min = f32::INFINITY;
    for (t, row) in logits.chunks_exact(256).enumerate() {
        let mut pick = top(row, 9);
        let gap = row[pick[7]] - row[pick[8]];
        ties += usize::from(gap == 0.0);
        narrow += usize::from(gap < 1e-3);
        min = min.min(gap);
        pick.pop();
        let ref_ids: Vec<_> = ids[8 * t..8 * t + 8].iter().map(|&v| v as usize).collect();
        if pick != ref_ids && order == 0 {
            println!(
                "first ordered router difference position {t} host {pick:?} recorded {ref_ids:?}"
            );
        }
        order += usize::from(pick != ref_ids);
        set += usize::from(sorted(pick.clone()) != sorted(ref_ids));
        let exp: Vec<_> = row
            .iter()
            .map(|x| (f64::from(*x) - f64::from(row[pick[0]])).exp())
            .collect();
        let z = exp.iter().sum::<f64>();
        host.extend(exp.iter().map(|x| (x / z) as f32));
    }
    println!(
        "router {N} ordered mismatches {order} set mismatches {set} ties {ties} min gap {min:.8} below 1e-3 {narrow}"
    );
    compare("router f64 softmax vs captured", &host, &probs);
}

fn main() {
    let root = std::env::args_os().nth(1).expect("path to c0");
    let cap = Capture(Path::new(&root));
    let w = model::Weights::open(gguf::locate::model_path()).unwrap();
    let model::Mixer::Attn(a) = &w.layers[3].mixer else {
        panic!("not QSA")
    };
    let eps = w.cfg.rms_eps;
    let base = w.cfg.rope_freq_base as f32;
    assert_eq!(w.cfg.rope_dims, 64);
    let k = cap.read("Kcur", 0, 512);
    let norm = cap.read("Kcur_normed", 0, 512);
    let rot = cap.read("Kcur", 1, 512);
    let g = a.k_norm.dequant(&w.model);
    let oracle: Vec<_> = k
        .chunks_exact(256)
        .flat_map(|x| ops::rms_norm(x, Some(&g), eps))
        .collect();
    let tree: Vec<_> = k
        .chunks_exact(256)
        .flat_map(|x| tree_norm(x, &g, eps))
        .collect();
    compare("K RMS f64 vs recorded", &oracle, &norm);
    compare("K RMS tree vs f64", &tree, &oracle);
    for fused in [false, true] {
        let mut test = norm.clone();
        for (i, h) in test.chunks_exact_mut(256).enumerate() {
            rotate(h, i / 2, base, fused);
        }
        compare(
            if fused {
                "K FMA vs recorded"
            } else {
                "K split vs recorded"
            },
            &test,
            &rot,
        );
    }
    let raw = cap.read("indexer_k_raw", 0, 128);
    let g = a.idx_k_norm.dequant(&w.model);
    let reference = cap.read("indexer_pool_k_new", 0, 32);
    let mut variants = vec![];
    for (i, v) in ["split", "fma", "tree", "norm-first", "last"]
        .iter()
        .enumerate()
    {
        let p = pools(&raw, &g, eps, base, v);
        compare(&format!("pool {i} {v} vs recorded"), &p, &reference);
        variants.push(p);
    }
    variants.push(reference); // recorded pool, host score only
    let selected = selection(&cap, &variants);
    router(&cap);
    attn::run(&cap, &selected, &rot);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lower_block_wins_equal_scores() {
        let scores = vec![0.; 513];
        assert_eq!(top(&scores, 512), (0..512).collect::<Vec<_>>());
    }

    #[test]
    fn pool_averages_before_norm() {
        let mut keys = vec![0.; 512];
        keys[0] = 4.;
        keys[129] = 2.;
        let unit = vec![1.; 128];
        let right = pools(&keys, &unit, 1e-6, 1e6, "split");
        let wrong = pools(&keys, &unit, 1e-6, 1e6, "norm-first");
        assert_eq!(right[0], 2. * right[1]);
        assert!((wrong[0] - wrong[1]).abs() < 1e-3);
    }
}
