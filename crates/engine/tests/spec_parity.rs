//! Greedy token IDs on fresh Q8 sequences with real F16 prompt ingestion.
//! PF_F16=1 cargo test -p engine --release --test spec_parity -- --ignored --nocapture
use engine::decode::Decoder;
use engine::sample::{N_VOCAB, SampleParams};
use engine::spec::{self, Config, Depth};
use serde_json::json;

#[test]
#[ignore = "needs the GPU and both shards"]
fn greedy_depths() {
    let w = model::Weights::open(gguf::locate::model_path()).unwrap();
    let tok = tokenizer::Tokenizer::from_gguf(&w.model).unwrap();
    let tpl = template::ChatTemplate::from_gguf(&w.model).unwrap();
    let g = gpu::Gpu::new().unwrap();
    let (dw, _) = engine::weights::load(&g, &w.model, 1 << 30).unwrap();
    let mut dec = Decoder::with_kv(
        &g,
        &dw,
        131072,
        w.cfg.rms_eps,
        w.cfg.rope_freq_base as f32,
        false,
        true,
    )
    .unwrap();
    dec.set_shortlist(
        &spec::shortlist_ids(&tok.special_ids(), 40960),
        spec::SHORTLIST_RING,
    )
    .unwrap();
    let mut failures = 0;
    for name in ["copy", "novel", "qwen-toolcall", "long"] {
        let ids = prompt(&tok, &tpl, name);
        let mut baseline = None;
        for (depth, force) in [(0, false), (1, false), (2, false), (3, false), (3, true)] {
            dec.reset().unwrap();
            dec.shortlist_clear_ring();
            let mut spoil = |round: usize, d: &mut Vec<u32>| {
                if !d.is_empty() {
                    let i = if round.is_multiple_of(2) {
                        0
                    } else {
                        d.len() - 1
                    };
                    d[i] = (d[i] + 7919) % N_VOCAB;
                }
            };
            let results = spec::generate(
                &w,
                &mut dec,
                &ids,
                None,
                Config {
                    n: 96,
                    depth: Depth::fixed(depth),
                    params: SampleParams::greedy(),
                    suffix: None,
                    eog: &[],
                    images: &[],
                    tamper: if force { Some(&mut spoil) } else { None },
                    first_logits: true,
                    prompt_window: true,
                    prefill: true,
                    ckpt_every: 0,
                    ckpt_gen: 0,
                    park: 0,
                    on_tokens: None,
                    cancel: None,
                    round_log: true,
                },
            )
            .unwrap();
            spec::check_log(&results, ids.len()).unwrap();
            let stats = &results.stats;
            assert_eq!(stats.reused, 0);
            assert_eq!(results.tokens.len(), 96);
            if depth != 0 {
                assert!(stats.drafted > 0)
            }
            let logits: Vec<_> = results
                .first_logits
                .unwrap()
                .into_iter()
                .map(|x| {
                    assert!(x.is_finite());
                    x.to_bits()
                })
                .collect();
            let (tokens, first) =
                baseline.get_or_insert_with(|| (results.tokens.clone(), logits.clone()));
            let token = results
                .tokens
                .iter()
                .zip(tokens.iter())
                .position(|(a, b)| a != b);
            let row = logits.iter().zip(first.iter()).position(|(a, b)| a != b);
            println!(
                "{name} prompt={} depth={depth} force={force} accepted={}/{} first_token_diff={token:?} first_logit_diff={row:?}",
                ids.len(),
                stats.accepted,
                stats.drafted
            );
            if token.is_some() || row.is_some() {
                failures += 1;
            }
        }
    }
    dec.destroy();
    dw.free(&g);
    assert_eq!(failures, 0);
}

fn prompt(tok: &tokenizer::Tokenizer, tpl: &template::ChatTemplate, name: &str) -> Vec<u32> {
    let req = if name.starts_with("qwen-") {
        serde_json::from_slice(&std::fs::read(gguf::locate::workload(name).unwrap()).unwrap())
            .unwrap()
    } else {
        json!({"messages":[{"role":"user","content":gguf::locate::prompt(name)}]})
    };
    let tools = req.get("tools").map(template::normalize_tools);
    let text = tpl
        .render(
            &template::normalize_messages(&req["messages"]),
            tools.as_ref(),
            None,
            true,
        )
        .unwrap();
    tok.encode(&text, true)
}

#[cfg(feature = "kernel-tuning")]
#[test]
#[ignore = "runs seven paired samples per prompt on the XTX"]
fn paired_decode() {
    compare(["base", "iq36", "preload"]);
}

#[cfg(feature = "kernel-tuning")]
#[test]
#[ignore = "isolate the GDN grid from the four-row preload on the XTX"]
fn paired_grid() {
    compare(["grid", "base", "preload"]);
}

#[cfg(feature = "kernel-tuning")]
#[test]
#[ignore = "measure the two other exact row schedules on the XTX"]
fn paired_rows() {
    compare(["base", "q4k48", "q5k68"]);
}

#[cfg(feature = "kernel-tuning")]
fn compare([control, first, second]: [&str; 3]) {
    let w = model::Weights::open(gguf::locate::model_path()).unwrap();
    let tok = tokenizer::Tokenizer::from_gguf(&w.model).unwrap();
    let tpl = template::ChatTemplate::from_gguf(&w.model).unwrap();
    let g = gpu::Gpu::new().unwrap();
    let (dw, _) = engine::weights::load(&g, &w.model, 1 << 30).unwrap();
    let mut dec = Decoder::with_kv(
        &g,
        &dw,
        131072,
        w.cfg.rms_eps,
        w.cfg.rope_freq_base as f32,
        false,
        true,
    )
    .unwrap();
    dec.set_shortlist(
        &spec::shortlist_ids(&tok.special_ids(), 40960),
        spec::SHORTLIST_RING,
    )
    .unwrap();

    dec.set_span(true).unwrap();
    let shapes = dec.mv_shapes();
    let mut count = 0;
    for name in [
        "novel",
        "copy",
        "reason",
        "qwen-patch",
        "qwen-toolcall",
        "long",
    ] {
        let ids = prompt(&tok, &tpl, name);
        for seed in if name == "novel" { 0..=7 } else { 1..=7 } {
            let mut reference = None;
            let (left, right) = if seed % 2 == 0 {
                (first, second)
            } else {
                (second, first)
            };
            for arm in [control, left, control, right, control] {
                dec.reset().unwrap();
                dec.shortlist_clear_ring();
                let mut shape = shapes;
                match arm {
                    "iq36" => shape.mvr_rpg[0] = 36,
                    "q4k48" => shape.mvr_rpg[1] = 48,
                    "q5k68" => shape.mvd_rpg = 68,
                    _ => {}
                }
                dec.set_mv_shapes(shape).unwrap();
                dec.set_window_delta(match arm {
                    "grid" => "128x4",
                    "preload" => "preload",
                    _ => "base",
                })
                .unwrap();
                let mut rng = engine::sample::Mt19937::new(seed);
                let result = spec::generate(
                    &w,
                    &mut dec,
                    &ids,
                    Some(&mut rng),
                    Config {
                        n: 128,
                        depth: Depth::SERVING,
                        params: SampleParams::bench(),
                        suffix: None,
                        eog: &[],
                        images: &[],
                        tamper: None,
                        first_logits: false,
                        prompt_window: true,
                        prefill: true,
                        ckpt_every: 0,
                        ckpt_gen: 0,
                        park: 0,
                        on_tokens: None,
                        cancel: None,
                        round_log: false,
                    },
                )
                .unwrap();
                let s = &result.stats;
                assert_eq!(s.reused, 0);
                assert!(s.gpu_s > 0.0);
                assert_eq!(result.tokens.len(), 128);
                let signature = (result.tokens, s.rounds, s.drafted, s.accepted);
                assert_eq!(
                    reference.get_or_insert_with(|| signature.clone()),
                    &signature,
                    "{name} seed={seed} {arm}"
                );
                if seed != 0 {
                    println!(
                        "PAIR {}",
                        json!({"case":name,"prompt":ids.len(),"seed":seed,"arm":arm,"rounds":s.rounds,"accepted":s.accepted,"drafted":s.drafted,"prompt_s":s.prompt_s,"wall_s":s.gen_s,"gpu_s":s.gpu_s,"first_s":s.first_s})
                    );
                    count += 1;
                }
            }
        }
    }
    assert_eq!(count, 210);
    dec.destroy();
    dw.free(&g);
}
