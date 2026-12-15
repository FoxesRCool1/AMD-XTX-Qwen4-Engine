//! Offline reduction of recorded shader outputs. The softmax is a numerical
//! reconstruction from Q and Q8 keys. No claim of identical reduction order.
use super::*;
use rayon::prelude::*;
use reference::ops::round_f16;
use std::collections::BTreeSet;

type Span = [usize; 2];
struct Keys {
    step: Vec<f32>,
    prefill: Vec<f32>,
    len: usize,
}

impl Keys {
    fn open(path: &Path, len: usize) -> Self {
        let raw = read(path).unwrap();
        assert_eq!(raw.len(), LAYERS * len * CELL);
        let mut step = vec![0.0; LAYERS * len * 512];
        step.par_chunks_exact_mut(256)
            .zip(raw.par_chunks_exact(272))
            .for_each(|(dest, x)| {
                for (b, group) in dest.chunks_exact_mut(32).enumerate() {
                    let scale = quant::f16_to_f32(u16::from_le_bytes([x[2 * b], x[2 * b + 1]]));
                    for (i, d) in group.iter_mut().enumerate() {
                        *d = scale * x[16 + 32 * b + i] as i8 as f32;
                    }
                }
            });
        let prefill = step.par_iter().map(|&x| round_f16(x)).collect();
        Self { step, prefill, len }
    }
    fn at(&self, l: usize, p: usize, pf: bool) -> &[f32] {
        let all = if pf { &self.prefill } else { &self.step };
        let off = (l * self.len + p) * 512;
        &all[off..off + 512]
    }
}

fn dot(x: &[f32], y: &[f32]) -> f32 {
    let mut a = [0.0; 8];
    for (q, k) in x.chunks_exact(8).zip(y.chunks_exact(8)) {
        for i in 0..8 {
            a[i] += q[i] * k[i];
        }
    }
    a.into_iter().sum::<f32>() / 16.0
}

fn masses(cells: &[usize], scores: &mut [[f32; 16]], spans: &[Span]) -> Vec<[f64; 16]> {
    let mut out = vec![[0.0; 16]; spans.len()];
    let ranges: Vec<_> = spans
        .iter()
        .map(|&[a, b]| cells.partition_point(|&c| c < a)..cells.partition_point(|&c| c < b))
        .collect();
    if ranges.iter().all(|r| r.is_empty()) {
        return out;
    }
    for h in 0..16 {
        let max = scores
            .iter()
            .map(|s| s[h])
            .fold(f32::NEG_INFINITY, f32::max);
        let mut z = 0.0;
        for s in scores.iter_mut() {
            s[h] = (s[h] - max).exp();
            z += s[h] as f64;
        }
        assert!(z.is_finite() && z >= 1.0);
        for (m, r) in out.iter_mut().zip(&ranges) {
            m[h] = scores[r.clone()].iter().map(|s| s[h] as f64).sum::<f64>() / z;
        }
    }
    out
}

fn attention(
    sel: &[u32],
    q: &[f32],
    spans: &[Span],
    keys: [&Keys; 2],
    layer: usize,
    pos: usize,
    pf: bool,
) -> Vec<[f64; 16]> {
    let mut cells = Vec::with_capacity(2051);
    for &b in sel {
        cells.extend(4 * b as usize..4 * b as usize + 4);
    }
    cells.extend((pos + 1) / 4 * 4..pos + 1);
    if !spans.iter().any(|&[a, b]| {
        cells
            .get(cells.partition_point(|&x| x < a))
            .is_some_and(|&x| x < b)
    }) {
        return vec![[0.0; 16]; spans.len()];
    }
    let mut scores = Vec::with_capacity(cells.len());
    for &c in &cells {
        let k = if c < keys[0].len {
            keys[0].at(layer, c, pf)
        } else {
            keys[1].at(layer, c - keys[0].len, pf)
        };
        let mut s = [0.0; 16];
        for (h, query) in q.chunks_exact(256).enumerate() {
            let base = h / 8 * 256;
            s[h] = dot(query, &k[base..base + 256]);
        }
        scores.push(s);
    }
    masses(&cells, &mut scores, spans)
}

// Scores were copied directly from the shader. Only their rank and the
// cutoff are determined here. Validate the entire selected set, including ties.
fn rank(s: &[f32], sel: &[u32], tracked: &BTreeSet<usize>) -> (f32, usize, Vec<Value>) {
    let before = |a: usize, b: usize| s[a] > s[b] || (s[a] == s[b] && a < b);
    let last = sel
        .iter()
        .map(|&b| b as usize)
        .reduce(|a, b| if before(a, b) { b } else { a })
        .unwrap();
    let mut count = 0;
    let mut tied = 0;
    for b in 0..s.len() {
        if before(b, last) {
            count += 1;
        }
        if s[b] == s[last] {
            tied += 1;
        }
    }
    assert_eq!(
        count + 1,
        sel.len(),
        "GPU selection disagrees with score order"
    );
    let detail = tracked
        .iter()
        .map(|&b| {
            let place = 1 + (0..s.len()).filter(|&j| before(j, b)).count();
            let hit = sel.binary_search(&(b as u32)).is_ok();
            assert_eq!(hit, place <= sel.len());
            json!([b, place, s[b], hit])
        })
        .collect();
    (s[last], tied, detail)
}

fn case(row: &Value, path: &Path, prefix: &Keys, output: &mut impl Write) {
    let id = name(row);
    let np = num(row, "tokens");
    let to = np + words(row).len() - 1;
    let suffix = Keys::open(&path.join(format!("{id}.keys")), to - cut(row));
    let raw = read(path.join(format!("{id}.trace"))).unwrap();
    let spans: Vec<Span> = ["evidence", "decoys", "values"]
        .iter()
        .flat_map(|&k| serde_json::from_value::<Vec<Span>>(row[k].clone()).unwrap())
        .collect();
    let blocks: BTreeSet<_> = spans
        .iter()
        .flat_map(|[a, b]| a / 4..b.div_ceil(4))
        .collect();
    let mut entries = Vec::new();
    let mut from = 0;
    for pos in num(row, "q0")..to {
        for layer in 0..LAYERS {
            let end = from + (512 + 4096 + (pos + 1) / 4) * 4;
            entries.push((pos, layer, &raw[from..end]));
            from = end;
        }
    }
    assert_eq!(from, raw.len());
    let lines: Vec<String> = entries
        .into_par_iter()
        .map(|(pos, l, data)| {
            let pf = pos < np - 1;
            let sel = tokens(&data[..2048]);
            let floats = |bytes: &[u8]| {
                tokens(bytes)
                    .into_iter()
                    .map(f32::from_bits)
                    .collect::<Vec<_>>()
            };
            let mut q = floats(&data[2048..18432]);
            if pf {
                q.iter_mut().for_each(|x| *x = round_f16(*x));
            }
            let scores = floats(&data[18432..]);
            assert!(sel.windows(2).all(|p| p[0] < p[1]));
            let (cutoff, tied, ranks) = rank(&scores, &sel, &blocks);
            let mass = attention(&sel, &q, &spans, [prefix, &suffix], l, pos, pf);
            let mut last = 0;
            let delta = sel
                .iter()
                .map(|&b| {
                    let diff = b - last;
                    last = b;
                    diff
                })
                .collect::<Vec<_>>();
            json!({
                "case": id, "pos": pos, "layer": 3+4*l, "sel_delta": delta,
                "cutoff": cutoff, "ties": tied, "blocks": ranks, "mass": mass
            })
            .to_string()
        })
        .collect();
    for line in lines {
        writeln!(output, "{line}").unwrap();
    }
}

pub fn reduce(rows: &[Value], path: &Path) {
    let mut out = BufWriter::new(File::create_new(path.join("observations.jsonl")).unwrap());
    for archive_rows in rows.chunk_by(|a, b| archive(a) == archive(b)) {
        let first = &archive_rows[0];
        let prefix = Keys::open(&path.join(format!("{}.keys", archive(first))), cut(first));
        for row in archive_rows {
            eprintln!("reducing {}", name(row));
            case(row, path, &prefix, &mut out);
        }
    }
    out.flush().unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_span_excludes_other_cells_and_includes_tail_in_denominator() {
        let mut scores = vec![[0.0; 16]; 6];
        scores[0][0] = 3f32.ln();
        let mass = masses(
            &[0, 1, 2, 3, 12, 13],
            &mut scores,
            &[[0, 1], [1, 3], [4, 12], [12, 14]],
        );
        assert!((mass[0][0] - 3.0 / 8.0).abs() < 1e-6);
        assert_eq!(mass[1][1], 2.0 / 6.0);
        assert_eq!(mass[2], [0.0; 16]);
        assert_eq!(mass[3][1], 2.0 / 6.0);
    }
    #[test]
    fn ties_favor_earlier_block() {
        let (_, tied, items) = rank(&[1., 4., 1., 0.], &[0, 1], &BTreeSet::from([0, 2]));
        assert_eq!(tied, 2);
        assert_eq!(
            items,
            vec![json!([0, 2, 1.0, true]), json!([2, 3, 1.0, false])]
        );
    }
}
