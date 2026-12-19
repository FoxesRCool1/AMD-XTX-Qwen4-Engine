//! An expert batch against the same chunks run one after another: the same bits everywhere.
//!
//! `PF_F16=1 PF_MAX_TOK=2048 PF_BATCH_TOK=8192 cargo test -p engine --release --test prefill batch_ -- \
//!  --ignored --nocapture --test-threads=1`
use super::*;
use engine::decode::{pf_batch, pf_max};

/// What a run leaves: sampled residual rows, the drafts and logits' choice after it, and the residual of
/// the chunk behind each inner checkpoint once the decoder is back there.
#[derive(PartialEq)]
struct Trace {
    last: Vec<u32>,
    after: Vec<u32>,
    resumed: Vec<Vec<u32>>,
}

fn bits(v: Vec<f32>) -> Vec<u32> {
    assert!(v.iter().all(|x| x.is_finite()));
    v.into_iter().map(f32::to_bits).collect()
}

fn run(dec: &mut Decoder, c: &Ctx, start: usize, calls: &[usize], batch: bool) -> Trace {
    dec.reset().unwrap();
    dec.checkpoint_trim(0, true);
    let fill = |dec: &mut Decoder, pos: usize, n: usize| {
        dec.prefill(&c.ids[pos..pos + n], pos as u32, &c.ples(pos, n), true)
            .unwrap();
    };
    for pos in 0..start {
        dec.draft(c.ids[pos], pos as u32, 0).unwrap();
        dec.step_quiet(c.ids[pos], pos as u32, &c.ple(pos)).unwrap();
    }
    // the calls of `batch` cover several chunks each, the marks are the chunk ends in between
    let (pf, mut pos, mut marks) = (pf_max() as usize, start, Vec::new());
    for &n in calls {
        let ends: Vec<usize> = (1..n.div_ceil(pf)).map(|i| pos + i * pf).collect();
        if batch {
            let marks = ends.iter().map(|&e| e as u32).collect::<Vec<_>>();
            dec.prefill_marked(
                &c.ids[pos..pos + n],
                pos as u32,
                &c.ples(pos, n),
                true,
                &marks,
            )
            .unwrap();
        } else {
            for at in (pos..pos + n).step_by(pf) {
                let k = pf.min(pos + n - at);
                fill(dec, at, k);
                if ends.contains(&(at + k)) {
                    dec.checkpoint((at + k) as u32, None).unwrap();
                }
            }
        }
        marks.extend(ends);
        pos += n;
    }
    let tail = (calls.last().unwrap() - 1) % pf;
    let col = if batch {
        calls.last().unwrap() - 1
    } else {
        tail
    };
    let last = bits(dec.prefill_residual(col as u32).unwrap());
    let mut after = Vec::new();
    for p in pos..pos + 12 {
        let (d, _) = dec.draft(c.ids[p], p as u32, 3).unwrap();
        after.extend(d.iter().map(|o| o.token));
        let greedy = SampleParams::greedy();
        let t = dec.step(c.ids[p], p as u32, &c.ple(p), &greedy).unwrap();
        after.push(t.0.token);
    }
    let resumed = marks
        .iter()
        .rev()
        .map(|&m| {
            dec.restore(m as u32).unwrap();
            fill(dec, m, 200);
            let mut row = bits(dec.prefill_residual(0).unwrap());
            row.extend(bits(dec.prefill_residual(199).unwrap()));
            let (d, _) = dec.draft(c.ids[m + 200], (m + 200) as u32, 3).unwrap();
            row.extend(d.iter().map(|o| o.token));
            row
        })
        .collect();
    Trace {
        last,
        after,
        resumed,
    }
}

/// Cold from 0, then from an odd position (open indexer block, a state to continue), with a last chunk
/// that is neither full nor a multiple of 64. With `KV_HOT` below the prompt the batches read and evict
/// cold cells (the server has batches from a ring of 15,360 on, `ring_batch`). `PF_CTX`, `KV_Q8` as in the other tests.
#[test]
#[ignore = "needs the GPU"]
fn batch_equals_chunks() {
    let env = |n: &str, d: usize| std::env::var(n).ok().map_or(d, |v| v.parse().unwrap());
    let (pf, full) = (pf_max() as usize, pf_batch() as usize);
    assert!(full > pf, "set PF_F16=1 and PF_BATCH_TOK");
    let c = setup(19000);
    let g = Gpu::new().unwrap();
    let (dw, _) = load(&g, &c.w.model, 1 << 30).unwrap();
    let mut dec = Decoder::with_kv(
        &g,
        &dw,
        env("PF_CTX", CTX as usize) as u32,
        c.w.cfg.rms_eps,
        c.w.cfg.rope_freq_base as f32,
        false,
        kv_q8(),
    )
    .unwrap();
    for (start, sizes) in [
        (0, vec![full, pf + 777]),
        (70, vec![full, full - 1]),
        (3, vec![pf + 1]),
    ] {
        let calls = &sizes;
        let want = run(&mut dec, &c, start, calls, false);
        let got = run(&mut dec, &c, start, calls, true);
        let diff = |a: &[u32], b: &[u32]| a.iter().zip(b).filter(|(x, y)| x != y).count();
        println!(
            "from {start}, calls {sizes:?}: {} words of the last residual differ, {} tokens after it, {:?} at the {} checkpoints",
            diff(&want.last, &got.last),
            diff(&want.after, &got.after),
            want.resumed
                .iter()
                .zip(&got.resumed)
                .map(|(a, b)| diff(a, b))
                .collect::<Vec<_>>(),
            want.resumed.len(),
        );
        assert!(want == got, "a batch left other bits than its chunks");
    }
    dec.destroy();
    dw.free(&g);
}
