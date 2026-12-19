//! Destructive, isolated replay of the last full 8K batch of the RF500 prompt.
//! Never return this decoder to a session. Earlier caches are released once
//! layer 35 finishes. Their ring bytes alone pay for a fresh contiguous arena.
use super::super::sweep::{CELL, Layout, PAGE, Window};
use super::*;
use crate::budget::{Runtime, Snapshot};
use crate::weights::SpillOrder;
use model::ple;
mod replay;
pub(in crate::decode::prefill) mod variants;

#[test]
#[ignore = "isolated XTX, three real RF windows, pinned 280"]
fn variant_windows() -> Result<()> {
    with_decoder(true, variants::campaign)
}

const CTX: u32 = 524288;
const START: u32 = 491520;
const BATCH: u32 = 8192;
const END: u32 = START + BATCH;
const IA: usize = 9;
const OUTPUT: u64 = BATCH as u64 * 2048 * 4;
const SELECT: u64 = BATCH as u64 * attn::SEL_COL_BYTES;

// Same fitted document as tools/roofline/capture.py at 500k, seed one,
// thinking disabled. Check every rendered ID before creating a Vulkan device.
fn prompt(w: &model::Weights) -> Vec<u32> {
    let output = std::process::Command::new("python3")
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools"))
        .args([
            "-B",
            "-c",
            "import context_probe as p; print(p.document(1,20169,62)[0],end='')",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let user = String::from_utf8(output.stdout).unwrap();
    let messages = serde_json::json!([{"role":"user","content":user}]);
    let template = template::ChatTemplate::from_gguf(&w.model).unwrap();
    let text = template
        .render(
            &template::normalize_messages(&messages),
            None,
            Some(template::Effort::Off),
            true,
        )
        .unwrap();
    let ids = tokenizer::Tokenizer::from_gguf(&w.model)
        .unwrap()
        .encode(&text, true);
    assert_eq!(ids.len(), 500000);
    let bytes: Vec<_> = ids.iter().flat_map(|x| x.to_le_bytes()).collect();
    let digest = benchrun::sha256_stdin(&bytes).unwrap();
    assert_eq!(
        digest,
        "186cf0eca6fc8d5ec01caed175bfcc3db56bf5b23ab767d517af34a3f05f925f"
    );
    println!("sweep ids={digest}");
    ids
}

#[test]
#[ignore = "isolated XTX, RF500 prompt, PF_BATCH_TOK=8192"]
fn deep_layer() -> Result<()> {
    assert!(std::env::var_os("PF_KV_SWEEP").is_none());
    with_decoder(false, replay_layer)
}

#[test]
#[ignore = "isolated XTX, PF_KV_SWEEP=pinned and PF_BATCH_TOK=8192"]
fn handoff() -> Result<()> {
    with_decoder(true, parity::check)
}
mod parity;

fn with_decoder(
    check: bool,
    f: fn(&Gpu, Decoder, &model::Weights, &[u32]) -> Result<()>,
) -> Result<()> {
    for name in [
        "KV_SLOTS",
        "KV_HOT",
        "PF_STAGE_EXTEND",
        "PF_STAGE_SLOTS",
        "PF_LAYERS",
        "PF_STAGE",
        "PF_ATTN_PAIR",
        "PF_ATTN_WMMA",
        "PF_RF",
        "PF_EXACT",
        "PF_STAGE_STATS",
        "DECODE_SKIP",
    ] {
        assert!(std::env::var_os(name).is_none(), "unset {name}");
    }
    set_prefill_format(PrefillFormat::F16);
    let w = model::Weights::open(gguf::locate::model_path()).unwrap();
    let ids = prompt(&w);
    assert!(w.cfg.context_train >= CTX as usize);
    let mut g = Gpu::new()?;
    assert!(g.name.contains("RX 7900 XTX"));
    let snapshot = Snapshot::read(&g, None).unwrap();
    println!("sweep snapshot={snapshot:?}");
    let spill = std::env::var("PF_KV_HOST_LAYERS")
        .unwrap_or_else(|_| "0".into())
        .parse()
        .unwrap();
    let (hot, admission) = [90112]
        .into_iter()
        .find_map(|hot| {
            let rt = Runtime {
                ctx: CTX,
                hot,
                q8: true,
                seqs: 1,
                chunk: PAGE,
                shortlist: 0,
                row: 0,
                ple: w.ngram.mapped_bytes,
                reserve: 1 << 30,
                cache_limit: None,
                park: 0,
                vision: None,
            };
            let single = rt.cost().unwrap();
            let mut cost = rt.cost_with_batch(BATCH).unwrap();
            println!(
                "sweep hot={hot} extra_device={} extra_bar={} extra_gather={}",
                cost.prefill - single.prefill,
                cost.bar - single.bar,
                cost.gather_ram - single.gather_ram
            );
            // Replay snapshot, selection dump, diagnostic copies and CPU comparison.
            cost.host_keep += 768 << 20;
            cost.gather_ram += if check { 2 << 30 } else { 512 << 20 };
            match cost.choose(&w.model, &snapshot, Some(spill), &SpillOrder::default()) {
                Ok(a) => Some((hot, a)),
                Err(e) => {
                    println!("sweep rejected hot={hot} {e}");
                    None
                }
            }
        })
        .expect("no admitted sweep plan");
    let admission = admission
        .recheck(&Snapshot::read(&g, None).unwrap())
        .unwrap();
    let limit = admission.cost.host_kv + admission.cost.checkpoints;
    let scratch = admission.cost.prefill;
    println!(
        "sweep hot={hot} slots={} scratch={scratch} need={:?}",
        admission.cost.slots, admission.need
    );
    g.enable_placement_checks(None);
    g.sweep_budget(
        admission.need[0] - gpu::DEVICE_KEEP + admission.need[1],
        true,
    )?;
    let (dw, _) = admission.upload(&g, &w.model)?;
    let mut d = Decoder::with_tier(
        &g,
        &dw,
        CTX,
        w.cfg.rms_eps,
        w.cfg.rope_freq_base as f32,
        false,
        true,
        hot,
    )?;
    d.set_host_cache_budget(Some(limit))?;
    let _load = d.select_with_batch(Some(PAGE), Some(BATCH), 0);
    assert_eq!((pf_max(), pf_batch()), (PAGE, BATCH));
    d.prefill_alloc()?;
    assert_eq!(d.prefill_bytes(), scratch);
    g.check_budget(Heap::Device, 0, gpu::DEVICE_KEEP)?;
    f(&g, d, &w, &ids)?;
    dw.free(&g);
    Ok(())
}

fn replay_layer(g: &Gpu, mut d: Decoder, w: &model::Weights, ids: &[u32]) -> Result<()> {
    let hot = d.kv_hot;
    d.reset()?;
    let mut rows = vec![0.; BATCH as usize * ple::WIDTH];
    for pos in (0..=START).step_by(BATCH as usize) {
        let prior = &ids[..pos as usize];
        let tokens = &ids[pos as usize..(pos + BATCH) as usize];
        ple::prompt_into(w, prior, tokens, &mut rows);
        if pos < START {
            d.prefill(tokens, pos, &rows, true)?;
            if (pos + BATCH).is_multiple_of(5 * BATCH) {
                println!("sweep reached {}", pos + BATCH);
            }
        } else {
            d.tier_sync(pos)?;
            d.tier_before(tier::TRUNK, pos, BATCH)?;
            d.pf.as_mut().unwrap().stage_text(tokens, pos, BATCH, &rows);
        }
    }
    let mut pf = d.pf.take().unwrap();
    assert!(!d.k.attn.shallow() && pf.pair.is_some() && pf.stage_on);
    pf.ring_end = Some(END);
    let base = pf.a;
    let chunks = parts(BATCH);
    for first in (0..36).step_by(9) {
        let mut r = g.record(false)?;
        d.record_batch(
            &mut r,
            &mut pf,
            &base,
            &chunks,
            START,
            true,
            first..first + 9,
        );
        g.run(&r.finish()?)?;
    }
    let plane = Layout::new(CTX, hot, 440)?.plane;
    for b in d.caches.drain(..IA) {
        g.free(b);
    }
    // No draft or decode work remains in this one-shot layer replay.
    // Release their unused cache storage before asking for the diagnostic pool.
    assert_eq!(d.caches.len(), 2);
    g.free(d.caches.pop().unwrap());
    for b in d.slotbufs.drain(..) {
        g.free(b);
    }
    let pool = g.buffer(Heap::Device, 2 * plane)?;
    assert_eq!(pool.addr % 256, 0);
    pool.check_addr("V", pool.addr + plane, plane);
    let mut replay = replay::Replay::new(&d, &pf, pool)?;
    replay.measure(&mut d, &mut pf)?;
    replay.free(g);
    pf.destroy(g);
    d.destroy();
    Ok(())
}
