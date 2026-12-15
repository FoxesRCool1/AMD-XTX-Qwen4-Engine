//! Reconstruct selected-cell attention at fixed Q and positions. The three
//! code choices separate the stored-scale effect from the tie convention.
use super::{Capture, N, compare};
use rayon::prelude::*;
use reference::{
    dump,
    ops::{dot, round_f16},
};

fn quantize(name: &str, x: &[f32]) -> [Vec<f32>; 2] {
    assert_eq!(x.len() % 32, 0);
    let mut old = Vec::with_capacity(x.len());
    let mut new = Vec::with_capacity(x.len());
    let (mut scale_changes, mut rule_changes) = (0, 0);
    let (mut raw_error, mut new_error) = (0., 0.);
    for row in x.chunks_exact(32) {
        let d = row.iter().fold(0f32, |m, v| m.max(v.abs())) / 127.;
        let stored = round_f16(d);
        let inv = |v: f32| if v == 0. { 0. } else { v.recip() };
        let away = |v: f32| v.signum() * (v.abs() + 0.5).floor();
        for &v in row {
            let a = away(v * inv(d));
            let b = away(v * inv(stored)).clamp(-127., 127.);
            let c = (v * inv(stored)).round_ties_even().clamp(-127., 127.);
            scale_changes += usize::from(a != b);
            rule_changes += usize::from(b != c);
            old.push(a * stored);
            new.push(c * stored);
            raw_error += f64::from(a * stored - v).powi(2);
            new_error += f64::from(c * stored - v).powi(2);
        }
    }
    println!(
        "{name} values {} scale changes {scale_changes} rule changes {rule_changes} SSE {raw_error:.8} -> {new_error:.8}",
        x.len()
    );
    [old, new]
}

fn softmax(x: &[f32], single: bool) -> Vec<f64> {
    let max = x.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    if single {
        let ex: Vec<_> = x.iter().map(|v| (v - max).exp()).collect();
        let sum = ex.iter().sum::<f32>();
        ex.iter().map(|v| f64::from(v / sum)).collect()
    } else {
        let ex: Vec<_> = x
            .iter()
            .map(|v| (f64::from(*v) - f64::from(max)).exp())
            .collect();
        let sum = ex.iter().sum::<f64>();
        ex.iter().map(|v| v / sum).collect()
    }
}
fn mix(p: &[f64], v: &[f32], offsets: &[usize]) -> Vec<f32> {
    let mut out = [0f64; 256];
    for (&pr, &off) in p.iter().zip(offsets) {
        for (z, &x) in out.iter_mut().zip(&v[off..off + 256]) {
            *z += pr * f64::from(x);
        }
    }
    out.into_iter().map(|v| v as f32).collect()
}
fn half(x: &[f32]) -> Vec<f32> {
    x.iter().copied().map(round_f16).collect()
}

pub(super) fn run(cap: &Capture, sel: &[Vec<usize>], k: &[f32]) {
    let q = cap.read("Qcur", 0, 4096);
    let v = cap.read("Vcur", 1, 512);
    let reference = cap.read("attn_pregate", 0, 4096);
    let [ka, kb] = quantize("K", k).map(|v| half(&v));
    let [va, vb] = quantize("V", &v).map(|v| half(&v));
    let (kf, vf) = (half(k), half(&v));
    let mut positions: Vec<_> = (0..N).step_by(128).collect();
    positions.extend([1, 2, 3, 2047, 2050, 2051, N - 1]);
    let rows: Vec<_> = positions
        .par_iter()
        .flat_map_iter(|&t| {
            let cells: Vec<_> = sel[t]
                .iter()
                .flat_map(|b| 4 * b..4 * b + 4)
                .chain((t + 1) / 4 * 4..=t)
                .collect();
            (0..16).map(move |h| (t, h, cells.clone()))
        })
        .map(|(t, h, cells)| {
            let start = (t * 16 + h) * 256;
            let qh = half(&q[start..start + 256]);
            let offsets: Vec<_> = cells.iter().map(|c| c * 512 + h / 8 * 256).collect();
            let scores = |key: &[f32]| {
                offsets
                    .iter()
                    .map(|&i| dot(&qh, &key[i..i + 256]) / 16.)
                    .collect::<Vec<_>>()
            };
            let f = scores(&kf);
            let a = scores(&ka);
            let b = scores(&kb);
            let pa = softmax(&a, false);
            let pb = softmax(&b, false);
            let top = |z: &[f32]| (0..z.len()).max_by(|&i, &j| z[i].total_cmp(&z[j])).unwrap();
            let outputs = [
                reference[start..start + 256].to_vec(),
                mix(&softmax(&f, false), &vf, &offsets),
                mix(&pa, &va, &offsets),
                mix(&pb, &va, &offsets),
                mix(&pa, &vb, &offsets),
                mix(&pb, &vb, &offsets),
                mix(&softmax(&a, true), &va, &offsets),
            ];
            (
                dump::kl_logits(&b, &a),
                usize::from(top(&a) != top(&b)),
                outputs,
            )
        })
        .collect();
    let kl = rows.iter().map(|x| x.0).sum::<f64>() / rows.len() as f64;
    let flips = rows.iter().map(|x| x.1).sum::<usize>();
    println!(
        "sampled heads {} K attention KL(old||rounded) {kl:.9} top cell flips {flips}",
        rows.len()
    );
    let out = |j: usize| {
        rows.iter()
            .flat_map(|r| r.2[j].iter().copied())
            .collect::<Vec<_>>()
    };
    for (name, i, j) in [
        ("F16 vs recorded", 1, 0),
        ("K only vs old", 3, 2),
        ("V only vs old", 4, 2),
        ("both vs old", 5, 2),
        ("softmax f32 vs f64", 6, 2),
        ("old vs F16", 2, 1),
        ("rounded vs F16", 5, 1),
    ] {
        compare(name, &out(i), &out(j));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zero_codes_and_shift_invariance() {
        assert_eq!(quantize("test", &[0.; 32]), [vec![0.; 32], vec![0.; 32]]);
        for single in [true, false] {
            let p = softmax(&[0., -1., -2.], single);
            assert_eq!(p, softmax(&[10_000., 9_999., 9_998.], single));
            assert!((p.iter().sum::<f64>() - 1.).abs() < 1e-6);
        }
    }
}
