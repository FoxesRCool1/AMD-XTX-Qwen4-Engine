//! LQ3 extends NR3 with a prefill window, multiple evidence spans and actual
//! shader scores. The control replays the same chunks and teacher forcing
//! without tracing. "reduce" reads the raw dumps on the CPU without Vulkan.
#[path = "lq3/reduce.rs"]
mod reduce;
use engine::decode::{Decoder, pf_max};
use engine::sample::SampleParams;
use gpu::Gpu;
use serde_json::{Value, json};
use std::fs::{File, read};
use std::io::{BufWriter, Write};
use std::path::Path;

const CTX: u32 = 131072;
const CELL: usize = 544;
const LAYERS: usize = 10;

fn num(row: &Value, key: &str) -> usize {
    row[key].as_u64().unwrap() as usize
}
fn name(row: &Value) -> &str {
    row["case"].as_str().unwrap()
}
fn archive(row: &Value) -> &str {
    name(row).rsplit_once('-').unwrap().0
}
fn cut(row: &Value) -> usize {
    num(row, "q0") / 2048 * 2048
}
fn tokens(bytes: &[u8]) -> Vec<u32> {
    bytes
        .chunks_exact(4)
        .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
        .collect()
}
fn words(row: &Value) -> Vec<u32> {
    serde_json::from_value(row["forced"].clone()).unwrap()
}

fn trace(dec: &Decoder<'_>, pos: usize, prefill: bool, out: &mut impl Write) {
    for layer in 0..LAYERS {
        let o = dec.qsa_observation(layer, pos as u32, prefill).unwrap();
        assert_eq!(o.blocks.len(), 512);
        assert!(o.query.iter().all(|x| x.is_finite()));
        assert!(o.scores.iter().all(|x| x.is_finite() && *x >= 0.0));
        let mut bytes = Vec::with_capacity((4608 + o.scores.len()) * 4);
        for x in o
            .blocks
            .into_iter()
            .chain(o.query.into_iter().chain(o.scores).map(f32::to_bits))
        {
            bytes.extend_from_slice(&x.to_le_bytes());
        }
        out.write_all(&bytes).unwrap();
    }
}

fn keys(dec: &Decoder<'_>, path: &Path, from: usize, to: usize) {
    let mut out = File::create_new(path).unwrap();
    for layer in 0..LAYERS {
        let data = dec
            .cache_read(layer, (from * CELL) as u64, (to - from) * CELL)
            .unwrap();
        out.write_all(&data).unwrap();
    }
}

fn prediction(dec: &Decoder<'_>, pos: usize, want: u32) -> Value {
    let logits = dec.logits().unwrap();
    assert!(logits.iter().all(|x| x.is_finite()));
    let (top, &m) = logits
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .unwrap();
    let z: f64 = logits.iter().map(|&x| (x as f64 - m as f64).exp()).sum();
    let score = logits[want as usize];
    let rank = 1 + logits.iter().filter(|&&s| s > score).count();
    json!({"pos":pos,"want":want,"top":top,"rank":rank,"logp":score as f64-m as f64-z.ln()})
}

fn capture(rows: &[Value], inputs: &Path, out: &Path, enabled: bool) {
    assert_eq!(pf_max(), 2048);
    assert_eq!(engine::attn::kv_hot(CTX, true), CTX);
    assert_eq!(engine::attn::AttnCache::cell_bytes(true) as usize, CELL);
    gpu::select_device("7900 XTX");
    let g = Gpu::new().unwrap();
    assert!(g.name.contains("7900 XTX"), "{}", g.name);
    eprintln!("{} ctx {CTX} resident Q8, trace={enabled}", g.name);
    let w = model::Weights::open(benchrun::default_model()).unwrap();
    let tok = tokenizer::Tokenizer::from_gguf(&w.model).unwrap();
    let (dw, _) = engine::weights::load(&g, &w.model, 1 << 30).unwrap();
    let mut dec = Decoder::with_kv(
        &g,
        &dw,
        CTX,
        w.cfg.rms_eps,
        w.cfg.rope_freq_base as f32,
        false,
        true,
    )
    .unwrap();
    dec.prefill_alloc().unwrap();
    let mut gold = File::create_new(out.join("gold.jsonl")).unwrap();
    let mut prefix = Vec::new();
    let mut previous = "";
    for row in rows {
        let id = name(row);
        let q0 = num(row, "q0");
        let np = num(row, "tokens");
        let end = cut(row);
        let forced = words(row);
        let mut ids = tokens(&read(inputs.join(format!("{id}.bin"))).unwrap());
        assert_eq!(ids.len(), np);
        assert_eq!(tok.encode(row["target"].as_str().unwrap(), false), forced);
        assert!(np - q0 <= 128 && np + forced.len() < CTX as usize);
        ids.extend_from_slice(&forced);
        let ple = model::ple::rows_for_sequence(&w.cfg, &ids);
        let embed = |i: usize, n: usize| -> Vec<f32> {
            ple[i..i + n]
                .iter()
                .flat_map(|r| model::ple::embedding(&w, r))
                .collect()
        };
        if enabled {
            dec.trace_qsa(q0 as u32, 128).unwrap();
        }
        if previous != archive(row) {
            dec.reset().unwrap();
            eprintln!("prefill {} to {end}", archive(row));
            for p in (0..end).step_by(2048) {
                dec.prefill(&ids[p..p + 2048], p as u32, &embed(p, 2048), false)
                    .unwrap();
            }
            dec.checkpoint(end as u32, None).unwrap();
            previous = archive(row);
            prefix = ids[..end].to_vec();
            if enabled {
                keys(&dec, &out.join(format!("{previous}.keys")), 0, end);
            }
        } else {
            assert_eq!(prefix, ids[..end]);
            dec.restore(end as u32).unwrap();
        }
        let count = np - 1 - end;
        dec.prefill(&ids[end..np - 1], end as u32, &embed(end, count), false)
            .unwrap();
        let mut raw = enabled
            .then(|| BufWriter::new(File::create_new(out.join(format!("{id}.trace"))).unwrap()));
        if let Some(file) = &mut raw {
            for p in q0..np - 1 {
                trace(&dec, p, true, file);
            }
        }
        let mut steps = Vec::new();
        for (t, &want) in forced.iter().enumerate() {
            let p = np - 1 + t;
            dec.step(ids[p], p as u32, &embed(p, 1), &SampleParams::greedy())
                .unwrap();
            steps.push(prediction(&dec, p, want));
            if let Some(file) = &mut raw {
                trace(&dec, p, false, file);
            }
        }
        if let Some(mut file) = raw {
            file.flush().unwrap();
            keys(&dec, &out.join(format!("{id}.keys")), end, ids.len() - 1);
        }
        writeln!(gold, "{}", json!({"case":id,"steps":steps})).unwrap();
        eprintln!(
            "{id} {} question/prefix, {} target positions",
            np - 1 - q0,
            steps.len()
        );
    }
    dec.destroy();
    dw.free(&g);
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    assert_eq!(
        args.len(),
        4,
        "lq3_trace capture|control|reduce INPUT_DIR RUN_DIR"
    );
    let input = Path::new(&args[2]);
    let out = Path::new(&args[3]);
    let rows: Vec<Value> =
        serde_json::from_slice(&read(input.join("manifest.json")).unwrap()).unwrap();
    assert!(!rows.is_empty());
    match args[1].as_str() {
        "capture" | "control" => {
            std::fs::create_dir(out).unwrap();
            capture(&rows, input, out, args[1] == "capture");
        }
        "reduce" => reduce::reduce(&rows, out),
        _ => panic!("unknown action"),
    }
}
