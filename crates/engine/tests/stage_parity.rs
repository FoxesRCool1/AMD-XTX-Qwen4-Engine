//! DC3. Test one admitted allocation per process, separately from timing.
//! Run stage_parity with --ignored --nocapture, DC3_CTX set to a context below
//! and both KV_HOT and PF_STAGE_SLOTS unset. Pass DC3_PLAIN=1 for the plain
//! 128K control. Otherwise the decoder gets an explicit 8192-cell ring,
//! even at 128K where the default geometry has no host cache.
//! Full-depth profiles with production ring sizes are a separate check.

use engine::attn::{HOT_AHEAD, TOP_BLOCKS, kv_hot};
use engine::budget::{Runtime, Snapshot};
use engine::decode::{Decoder, PrefillFormat, set_prefill_format};
use engine::sample::{N_VOCAB, SampleParams};
use engine::weights::{DeviceWeights, SpillOrder};
use gpu::{Gpu, Heap};
use model::ple;
use std::hash::{DefaultHasher, Hash, Hasher};

const CUT: usize = 16384;
const FULL: usize = 2048;
const ODD: usize = CUT + FULL + 193;
const END: usize = ODD + 128;
const CHUNKS: [(usize, usize); 3] = [(CUT, FULL), (CUT + FULL, 193), (ODD, 128)];
const CAP: u32 = 600;

fn bits(v: Vec<f32>) -> Vec<u32> {
    assert!(v.iter().all(|x| x.is_finite()));
    v.into_iter().map(f32::to_bits).collect()
}

fn feed(d: &mut Decoder, w: &model::Weights, ids: &[u32], pos: usize, n: usize) {
    let tokens = &ids[pos..pos + n];
    let mut pl = vec![0.0; n * ple::WIDTH];
    ple::prompt_into(w, &ids[..pos], tokens, &mut pl);
    d.prefill(tokens, pos as u32, &pl, true).unwrap();
}

#[derive(Hash)]
struct Chunk {
    sel: Vec<[Vec<u32>; 10]>,
    rows: Vec<Vec<u32>>,
}

fn inspect(d: &Decoder, pos: usize, n: usize, slots: Option<u32>) -> Chunk {
    let sel = d.pf_sel().unwrap();
    assert_eq!(sel.len(), n);
    let ring_end = pos as u32 + HOT_AHEAD.max((n as u32).next_multiple_of(64));
    let cutoff = d.kv_hot().map_or(0, |h| ring_end.saturating_sub(h));
    let mut seen = vec![[false; 10]; (pos + n) / 4];
    let mut requests = [0u32; 10];
    let mut unique = [0u32; 10];
    let mut mixed = [0u32; 10];
    for (col, layers) in sel.iter().enumerate() {
        for (i, blocks) in layers.iter().enumerate() {
            assert_eq!(blocks.len(), TOP_BLOCKS as usize);
            assert!(blocks.windows(2).all(|p| p[0] < p[1]));
            assert!((blocks[blocks.len() - 1] + 1) as usize * 4 <= pos + col + 1);
            // The ring is wider than these chunks. An open tail is hot, but
            // the first visible block can straddle the unaligned cutoff.
            for &b in blocks {
                if 4 * b >= cutoff {
                    break;
                }
                if 4 * b + 3 >= cutoff {
                    mixed[i] += 1;
                } else {
                    requests[i] += 1;
                    if !seen[b as usize][i] {
                        seen[b as usize][i] = true;
                        unique[i] += 1;
                    }
                }
            }
        }
    }
    for i in 0..10 {
        println!(
            "dc3_cpu pos={pos} n={n} layer={} requests={} unique={} \
             mixed_requests={} mixed_cells={}",
            4 * i + 3,
            requests[i],
            unique[i],
            mixed[i],
            mixed[i] * (cutoff % 4)
        );
    }
    // The post-fence diagnostic counter belongs to the final layer.
    let cold = unique[9];
    let count = d.pf_stage_count().unwrap();
    println!("pos={pos} n={n} last_layer_cold={cold} stage={count:?}");
    assert_eq!(count, slots.map(|s| (s, cold)), "missing or wrong claims");
    if d.kv_hot().is_some() {
        assert!(cold > 0, "fixture selected no cold blocks");
        if n == FULL {
            assert!(cold > CAP, "fixture did not exercise overflow");
        }
    }
    let rows = (0..n - 1)
        .step_by(64)
        .chain([n - 1])
        .map(|col| bits(d.prefill_residual(col as u32).unwrap()))
        .collect();
    Chunk { sel, rows }
}

#[derive(PartialEq, Hash)]
struct Step {
    logits: Vec<u32>,
    sel: Vec<Vec<u32>>,
    token: u32,
    draft: u32,
    margin: u32,
}

fn step(d: &mut Decoder, w: &model::Weights, ids: &[u32], pos: usize) -> Step {
    let mut pl = [0.0; ple::WIDTH];
    ple::window_into(w, &ids[..pos], &ids[pos..=pos], &mut pl);
    let draft = d.draft(ids[pos], pos as u32, 1).unwrap().0;
    let (pick, _) = d
        .step(ids[pos], pos as u32, &pl, &SampleParams::greedy())
        .unwrap();
    let logits = bits(d.logits().unwrap());
    assert_eq!(logits.len(), N_VOCAB as usize);
    Step {
        logits,
        sel: d.snapshots().unwrap().sel,
        token: pick.token,
        draft: draft[0].token,
        margin: draft[0].margin.to_bits(),
    }
}

// Keep device and BAR allocations and their high-water marks unchanged in
// every arm. Include the same debug buffers in the off arm and its admission.
fn held(g: &Gpu) -> [(u64, u64); 2] {
    [Heap::Device, Heap::Bar].map(|heap| {
        let h = g.held(heap);
        (h.bytes, h.peak)
    })
}

fn check_invalid_layouts(g: &Gpu, w: &model::Weights, dw: &DeviceWeights) {
    let usage = || [Heap::Device, Heap::Bar, Heap::Host].map(|h| g.held(h));
    let before = (usage(), g.clock().runs);
    for (ctx, seqs) in [(196608, 1), (1048576, 2)] {
        let err = match Decoder::with_seqs(
            g,
            dw,
            ctx,
            w.cfg.rms_eps,
            w.cfg.rope_freq_base as f32,
            false,
            true,
            8192,
            false,
            seqs,
        ) {
            Ok(d) => {
                d.destroy();
                panic!("unexpected admission ctx={ctx} seqs={seqs}");
            }
            Err(gpu::Error::Missing(reason)) => reason,
            Err(other) => panic!("unexpected layout error {other}"),
        };
        assert_eq!(
            err,
            format!("unsupported decoder layout (ctx={ctx}, hot=8192, q8=true, seqs={seqs})")
        );
        assert_eq!((usage(), g.clock().runs), before, "layout guard ran late");
        println!("dc3_guard ctx={ctx} seqs={seqs} heaps=unchanged runs=0");
    }
}

#[test]
#[ignore = "needs an isolated XTX, model and explicit DC3_CTX"]
fn stage_parity() {
    let ctx: u32 = std::env::var("DC3_CTX").unwrap().parse().unwrap();
    assert!(matches!(
        ctx,
        131072 | 262144 | 393216 | 524288 | 786432 | 1048576
    ));
    let hot = match std::env::var("DC3_PLAIN").as_deref() {
        Ok("1") if ctx == 131072 => ctx,
        Ok("0") | Err(_) => 8192,
        _ => panic!("DC3_PLAIN=1 is only for 131072"),
    };
    let tiered = hot < ctx;
    for key in [
        "PF_STAGE_SLOTS",
        "PF_LAYERS",
        "DECODE_SKIP",
        "KV_SLOTS",
        "KV_HOT",
    ] {
        assert!(std::env::var_os(key).is_none(), "unset {key}");
    }
    let default_hot = kv_hot(ctx, true);
    if ctx == 131072 {
        assert_eq!(default_hot, ctx);
    }
    set_prefill_format(PrefillFormat::F16);
    let w = model::Weights::open(gguf::locate::model_path()).unwrap();
    assert!(w.cfg.context_train >= ctx as usize);
    let tok = tokenizer::Tokenizer::from_gguf(&w.model).unwrap();
    let ids = tok.encode(&gguf::locate::prompt("long"), false);
    assert!(ids.len() >= END + 3);
    let mut changed = ids.clone();
    for id in &mut changed[CUT..=END] {
        *id = (*id + 1) % N_VOCAB;
    }
    let mut g = Gpu::new().unwrap();
    assert!(g.name.contains("RX 7900 XTX"));
    let chunk = Decoder::preferred_chunk(&g.name);
    assert_eq!(chunk as usize, FULL);
    let mut cost = Runtime {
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
    }
    .cost()
    .unwrap();
    cost.decoder += 2 << 20; // Step snapshots
    cost.gather_ram += 512 << 20; // CPU reference and selection readbacks
    cost.host_keep += 64 << 20; // Mapped selection dump
    let snapshot = || Snapshot::read(&g, None).unwrap();
    let a = cost
        .choose_serving(&w.model, &snapshot(), Some(0), &SpillOrder::default(), true)
        .unwrap()
        .recheck(&snapshot())
        .unwrap();
    let limit = a.cost.host_kv + a.cost.checkpoints;
    assert!(
        a.cost.checkpoints >= 512 << 20,
        "insufficient host checkpoint budget"
    );
    println!(
        "ctx={ctx} hot={hot} chunk={chunk} need={:?} system={}",
        a.need, a.system
    );
    g.enable_placement_checks(None);
    let (dw, _) = a.upload(&g, &w.model).unwrap();
    eprintln!("dc3_uploaded ctx={ctx} hot={hot}");
    check_invalid_layouts(&g, &w, &dw);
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
    assert_eq!(d.kv_hot(), tiered.then_some(hot));
    assert_eq!(
        d.prefill_bytes(),
        cost.prefill,
        "planner and allocation differ"
    );
    println!(
        "dc3_geometry ctx={ctx} hot={hot} default_hot={default_hot} scratch={}",
        cost.prefill
    );
    d.enable_snapshots().unwrap();
    g.check_budget(Heap::Device, 0, gpu::DEVICE_KEEP).unwrap();
    d.set_pf_stage(false).unwrap();
    d.reset().unwrap();
    for pos in (0..CUT).step_by(FULL) {
        // Check the production placement before any test hook recomputes it.
        if pos + FULL == CUT {
            d.set_pf_stage(true).unwrap();
        }
        feed(&mut d, &w, &ids, pos, FULL);
    }
    let startup = d.pf_stage_count().unwrap();
    let extend = std::env::var("PF_STAGE_EXTEND").is_ok_and(|s| s == "1");
    println!("dc3_startup extend={} count={startup:?}", extend as u8);
    d.checkpoint(CUT as u32, Some(ids[CUT])).unwrap();
    d.set_pf_sel_dump(true).unwrap();
    let allocation = held(&g);
    let family = d.set_pf_stage_extension(false, None).unwrap();
    let extended = d.set_pf_stage_extension(true, None).unwrap();
    let configured = if extend { extended } else { family };
    assert_eq!(startup.map(|(_, n)| n > 0), tiered.then_some(true));
    assert_eq!(startup.map(|(slots, _)| slots), configured.map(|(_, n)| n));
    println!("family={family:?} extended={extended:?} held={allocation:?}");
    if tiered {
        let (mixer, slots) = extended.expect("missing extension");
        assert!(mixer && slots > family.map_or(0, |(_, n)| n));
        assert!(family.is_some_and(|(m, _)| !m));
    } else {
        assert_eq!((family, extended), (None, None));
    }
    let mut arms = vec![("off", None), ("family", family), ("extended", extended)];
    if tiered {
        arms.push(("overflow", Some((true, CAP))));
    }
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut state = Vec::new();
    let mut steps: Vec<Step> = Vec::new();
    for (arm, expected) in arms {
        g.check_budget(Heap::Device, 0, gpu::DEVICE_KEEP).unwrap();
        println!("arm={arm} stage={expected:?}");
        if arm != "off" {
            // Overwrite the complete test suffix so missing K/V writes cannot
            // read the preceding arm's correct bytes.
            d.checkpoint_trim(CUT as u32, false);
            d.restore(CUT as u32).unwrap();
            d.set_pf_stage(false).unwrap();
            for (pos, n) in CHUNKS {
                feed(&mut d, &w, &changed, pos, n);
            }
            let cap = (arm == "overflow").then_some(CAP);
            assert_eq!(
                d.set_pf_stage_extension(arm != "family", cap).unwrap(),
                expected
            );
        } else {
            d.set_pf_stage(false).unwrap();
        }
        d.restore(CUT as u32).unwrap();
        for (i, (pos, n)) in CHUNKS.into_iter().enumerate() {
            println!("dc3_inspect arm={arm} pos={pos} n={n}");
            feed(&mut d, &w, &ids, pos, n);
            let got = inspect(&d, pos, n, expected.map(|(_, slots)| slots));
            if arm == "off" {
                chunks.push(got);
            } else {
                assert!(got.sel == chunks[i].sel, "{arm} selection at chunk {pos}");
                assert!(got.rows == chunks[i].rows, "{arm} residual at chunk {pos}");
            }
        }
        // Logical K/V including host cells, pooled keys, all raw-key rings,
        // MTP, GDN, PLE history and the final hidden row. Compare every byte.
        let len = END as u32;
        d.checkpoint(len, Some(ids[END])).unwrap();
        let size = d.snapshot_bytes(len).unwrap();
        let saved = d
            .pf_debug_snapshot(len, |b| {
                assert_eq!(b.len() as u64, size);
                if arm == "off" {
                    state.extend_from_slice(b);
                } else if let Some(i) = state.iter().zip(b).position(|(a, b)| a != b) {
                    panic!("{arm} checkpoint/KV mismatch at byte {i}");
                }
                true
            })
            .unwrap();
        assert!(saved, "{arm} checkpoint unavailable");
        // Close the partial quartet, then poison the next position and replay.
        for pass in 0..2 {
            if pass == 1 {
                d.restore(len).unwrap();
                let mut wrong = ids.clone();
                wrong[END] = changed[END];
                let altered = step(&mut d, &w, &wrong, END);
                assert!(
                    altered.logits != steps[0].logits,
                    "poison did not change logits"
                );
                d.restore(len).unwrap();
            }
            for pos in END..END + 3 {
                let got = step(&mut d, &w, &ids, pos);
                if arm == "off" && pass == 0 {
                    steps.push(got);
                } else {
                    assert!(
                        got == steps[pos - END],
                        "{arm} decode mismatch pass={pass} pos={pos}"
                    );
                }
            }
        }
        let free = Snapshot::read(&g, None).unwrap().effective(0).free();
        assert_eq!(held(&g), allocation, "{arm} changed VRAM allocation");
        assert!(free >= gpu::DEVICE_KEEP, "{arm} insufficient VRAM headroom");
        println!("arm={arm} checkpoint_bytes={size} free_device={free} ok");
    }
    d.destroy();
    dw.free(&g);
    // Compare separate diagnostic processes built with the same binary.
    // All checks within this test compare the original data directly.
    fn fingerprint(value: impl Hash) -> u64 {
        let mut h = DefaultHasher::new();
        value.hash(&mut h);
        h.finish()
    }
    println!(
        "dc3_reference chunks={:016x} state={:016x} steps={:016x}",
        fingerprint(&chunks),
        fingerprint(&state),
        fingerprint(&steps)
    );
    println!("stage_parity ctx={ctx} hot={hot} end={END} logits={N_VOCAB} passed");
}
