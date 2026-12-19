//! C08 end-of-cache address test. A controlled fixture is fed through every
//! position. This is separate from the rendered prompt and retrieval tests.
//!
//! Use a fresh process after the preceding capacity passes. For example
//! C08_CTX=786432 PF_BATCH_TOK=0 cargo test --offline --locked --release
//! -p engine --test upper_tail -- --ignored --nocapture
//! A small rehearsal uses C08_CTX=16384 KV_HOT=4096.

use engine::attn::{AttnCache, kv_hot};
use engine::budget::{Runtime, Snapshot};
use engine::decode::{Decoder, PrefillFormat, set_prefill_format};
use engine::sample::{N_VOCAB, SampleParams};
use engine::weights::SpillOrder;
use gpu::Gpu;
use model::ple;
use std::panic::{AssertUnwindSafe, catch_unwind};

// Exercise the real low-level preconditions with a window still pending.
// Its independent accept-first checks also block submission if a length
// guard regresses. The endpoint separately returns a 400 for a full prompt.
fn refused(expected: &str, f: impl FnOnce()) {
    let err = catch_unwind(AssertUnwindSafe(f)).expect_err("missing decoder guard");
    let msg = err
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| err.downcast_ref::<&str>().copied())
        .unwrap();
    assert!(msg.contains(expected), "{msg}");
}

fn tail_bytes(d: &Decoder, ctx: u32, hot: u32) -> Vec<u8> {
    let mut c = AttnCache::plain(ctx, 0, true);
    c.hot = hot;
    let cell = AttnCache::cell_bytes(true);
    let at = u64::from((ctx - 1) % hot) * cell;
    let pool = c.pooled() + u64::from(ctx / 4 - 1) * 256;
    let raw = c.ring() + u64::from((ctx - 1) % 8) * 256;
    assert_eq!(pool + 256, c.ring());
    assert_eq!(raw + 256, AttnCache::bytes_hot(ctx, true, hot));
    let mut bytes = vec![];
    for cache in 0..11 {
        for (off, len) in [
            (c.k() + at, cell),
            (c.v() + at, cell),
            (pool, 256),
            (raw, 256),
        ] {
            let b = d.cache_read(cache, off, len as usize).unwrap();
            assert!(b.iter().any(|&v| v != 0), "empty cache {cache} at {off}");
            bytes.extend(b);
        }
    }
    bytes
}

#[test]
#[ignore = "requires an isolated XTX and explicit C08_CTX"]
fn last_position_rollback_and_mtp() {
    let ctx: u32 = std::env::var("C08_CTX")
        .expect("select a validated stage")
        .parse()
        .unwrap();
    assert!(matches!(ctx, 16384 | 786432 | 1048576));
    let hot = kv_hot(ctx, true);
    assert!((4096..ctx).contains(&hot));
    let w = model::Weights::open(gguf::locate::model_path()).unwrap();
    assert!(w.cfg.context_train >= ctx as usize);
    let tok = tokenizer::Tokenizer::from_gguf(&w.model).unwrap();
    let source = tok.encode(&gguf::locate::prompt("long250k"), false);
    let ids: Vec<_> = source.iter().copied().cycle().take(ctx as usize).collect();
    let last = ids.len() - 1;
    let cut = ids.len() - 4;

    set_prefill_format(PrefillFormat::F16);
    let mut g = Gpu::new().unwrap();
    assert!(g.name.contains("RX 7900 XTX"));
    let chunk = Decoder::preferred_chunk(&g.name);
    assert!(matches!(chunk, 1024 | 2048));
    let plan = Runtime {
        ctx,
        hot,
        q8: true,
        seqs: 1,
        chunk,
        shortlist: 0,
        row: 0,
        ple: w.ngram.mapped_bytes,
        reserve: 1 << 30,
        cache_limit: None,
        park: 0,
        vision: None,
    };
    let snapshot = || Snapshot::read(&g, None).unwrap();
    let a = plan
        .cost()
        .unwrap()
        .choose_serving(&w.model, &snapshot(), Some(0), &SpillOrder::default(), true)
        .unwrap()
        .recheck(&snapshot())
        .unwrap();
    let limit = a.cost.host_kv + a.cost.checkpoints;
    assert!(a.cost.checkpoints > 0);
    println!(
        "ctx={ctx} hot={hot} chunk={chunk} need={:?} system={}",
        a.need, a.system
    );
    g.enable_placement_checks(None);
    let (dw, _) = a.upload(&g, &w.model).unwrap();
    let mut d = Decoder::with_tier(
        &g,
        &dw,
        ctx,
        w.cfg.rms_eps,
        w.cfg.rope_freq_base as f32,
        false,
        true,
        hot,
    )
    .unwrap();
    d.set_host_cache_budget(Some(limit)).unwrap();
    let _load = d.select_planned_chunk(Some(chunk));
    d.prefill_alloc().unwrap();
    d.reset().unwrap();
    let mut buf = vec![0.0; chunk as usize * ple::WIDTH];
    let start = std::time::Instant::now();
    for pos in (0..cut).step_by(chunk as usize) {
        let n = (cut - pos).min(chunk as usize);
        let pl = &mut buf[..n * ple::WIDTH];
        ple::prompt_into(&w, &ids[..pos], &ids[pos..pos + n], pl);
        assert!(d.prefill_fits(pos as u32, n as u32));
        d.prefill(&ids[pos..pos + n], pos as u32, pl, true).unwrap();
        if (pos + n).is_multiple_of(131072) || pos + n == cut {
            println!(
                "fed={} elapsed_s={:.3}",
                pos + n,
                start.elapsed().as_secs_f64()
            );
        }
    }
    d.checkpoint(cut as u32, Some(ids[cut])).unwrap();
    let greedy = SampleParams::greedy();
    let feed = |d: &mut Decoder, pos: usize| {
        let mut pl = [0.0; ple::WIDTH];
        ple::window_into(&w, &ids[..pos], &ids[pos..=pos], &mut pl);
        d.draft(ids[pos], pos as u32, 0).unwrap();
        d.step(ids[pos], pos as u32, &pl, &greedy).unwrap();
    };
    for pos in cut..=last {
        feed(&mut d, pos);
    }
    let expected = d.logits().unwrap();
    assert!(expected.iter().all(|x| x.is_finite()));
    let reference = tail_bytes(&d, ctx, hot);

    let mut wrong = ids[cut..].to_vec();
    wrong[3] = (wrong[3] + 1) % N_VOCAB;
    let pl = &mut buf[..4 * ple::WIDTH];
    ple::window_into(&w, &ids[..cut], &wrong, pl);
    // Overwrite the reference's last cell in both trunk and MTP. A missed
    // write on replay must not pass merely by reading stale reference data.
    d.restore(cut as u32).unwrap();
    for pos in cut..last {
        feed(&mut d, pos);
    }
    d.draft(wrong[3], last as u32, 0).unwrap();
    d.step(wrong[3], last as u32, &pl[3 * ple::WIDTH..], &greedy)
        .unwrap();
    let altered = tail_bytes(&d, ctx, hot);
    let stride = reference.len() / 11;
    for (a, b) in altered
        .chunks_exact(stride)
        .zip(reference.chunks_exact(stride))
    {
        assert_ne!(a, b, "cache ignored changed token at {last}");
    }
    d.restore(cut as u32).unwrap();
    assert_eq!(d.draft(ids[cut], cut as u32, 3).unwrap().0.len(), 3);
    d.window(&wrong, cut as u32, pl, &[greedy; 4]).unwrap();
    assert!(!d.prefill_fits(ctx, 1));
    println!("expecting three caught length assertions before GPU submission");
    refused("beyond the context", || {
        let _ = d.step(ids[last], ctx, &pl[..ple::WIDTH], &greedy);
    });
    refused("drafts beyond the context", || {
        let _ = d.draft(ids[last], ctx, 0);
    });
    refused("drafts beyond the context", || {
        let _ = d.draft(ids[last], ctx - 1, 2);
    });
    d.accept(3);
    feed(&mut d, last);
    let got = d.logits().unwrap();
    let actual = tail_bytes(&d, ctx, hot);
    d.destroy();
    dw.free(&g);
    assert_eq!(got.len(), expected.len());
    assert!(
        got.iter()
            .zip(&expected)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
    assert!(actual == reference, "cache bytes changed across rollback");
    println!(
        "last={last} logits={} cache_bytes={} rejected_pos={ctx}",
        got.len(),
        actual.len()
    );
}
