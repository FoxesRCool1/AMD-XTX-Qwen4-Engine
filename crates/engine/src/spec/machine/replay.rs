//! TR10. Give a cold test request the *actual* prefill ranges of a warm
//! conversation. The gaps include generated tokens and short quiet tails.
//! No request on the serving endpoint can override the chunk plan.
use super::*;
use std::ops::Range;

fn request(
    w: &model::Weights,
    dec: &mut Decoder,
    sess: &mut Session,
    ids: &[u32],
    cfg: Settings<'_>,
    cuts: Option<&[Range<usize>]>,
) -> Generated {
    let mut g = Gen::start(w, dec, sess, ids, cfg).unwrap();
    if let Some(cuts) = cuts {
        assert_eq!(g.pos, 0, "replay must be cold");
        g.hdrs = cuts.iter().map(|c| c.end).collect();
        // Quiet steps have the arithmetic of decode windows. End each gap
        // exactly at the next chunk, even when it is only one token long.
        g.cfg.prompt_window = false;
    }
    while g.phase() == Phase::Prompt {
        if let Some(cuts) = cuts {
            g.cfg.prefill = cuts
                .get(sess.marks.chunks.len())
                .is_some_and(|c| c.start == g.pos);
        }
        g.prompt_step(dec, sess, usize::MAX).unwrap();
    }
    if let Some(cuts) = cuts {
        assert_eq!(sess.marks.chunks, cuts, "cold replay missed a cut");
    }
    let mut rng = Mt19937::new(11);
    let mut hooks = Hooks {
        rng: Some(&mut rng),
        ..Default::default()
    };
    while g.phase() == Phase::Rounds {
        g.round(dec, &mut hooks).unwrap();
    }
    g.finish(sess)
}

fn equal(a: &Generated, b: &Generated) -> bool {
    a.tokens == b.tokens
        && a.first_logits
            .as_ref()
            .unwrap()
            .iter()
            .map(|v| v.to_bits())
            .eq(b.first_logits.as_ref().unwrap().iter().map(|v| v.to_bits()))
}

/// The six discrepancies in the second T20 control. Seed the live session
/// with its last cold request just as tools/tool-routing/cache.py does.
#[test]
#[ignore = "needs the XTX, model and captured tool-routing cache requests"]
fn tool_cache_cuts() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runs/tool-routing/cache");
    let w = model::Weights::open(gguf::locate::model_path()).unwrap();
    let tok = tokenizer::Tokenizer::from_gguf(&w.model).unwrap();
    let tpl = template::ChatTemplate::from_gguf(&w.model).unwrap();
    let id = |s| tok.token_id(s).unwrap();
    let eog = [id("<|im_end|>"), id("<|endoftext|>")];
    let cfg = Settings {
        n: 160,
        depth: Depth::SERVING,
        params: SampleParams {
            temp: 0.,
            top_p: 0.8,
            present: 1.5,
            n_hist: 64,
            ..SampleParams::bench()
        },
        eog: &eog,
        first_logits: true,
        prompt_window: true,
        prefill: true,
        ckpt_every: Config::CKPT_EVERY,
        ckpt_gen: Config::CKPT_GEN,
        park: 0,
        cancel: None,
        round_log: false,
        images: &[],
        suffix: Some(suffix::SuffixPolicy::auto(
            ["<think>", "</think>", "<tool_call>", "</tool_call>"].map(id),
        )),
    };
    crate::decode::set_prefill_format(crate::decode::PrefillFormat::F16);
    assert_eq!(crate::decode::pf_max(), 1024);
    let gpu = gpu::Gpu::new().unwrap();
    let (dw, _) = crate::weights::load(&gpu, &w.model, 1 << 30).unwrap();
    let mut dec = Decoder::with_tier(
        &gpu,
        &dw,
        131072,
        w.cfg.rms_eps,
        w.cfg.rope_freq_base as f32,
        false,
        true,
        65536,
    )
    .unwrap();
    dec.set_shortlist(&shortlist_ids(&tok.special_ids(), 40960), SHORTLIST_RING)
        .unwrap();
    let mut failed = 0;
    for (name, cases) in [
        ("K0-4096", &[(8, 11829), (9, 11848)][..]),
        ("K3-4096", &[(9, 6228)]),
        ("K2-32768", &[(12, 34528)]),
        ("K3-32768", &[(9, 33109), (12, 33671)]),
    ] {
        let data = std::fs::read(path.join(format!("{name}.json"))).unwrap();
        let bodies: Vec<serde_json::Value> = serde_json::from_slice(&data).unwrap();
        let prompts: Vec<_> = bodies
            .iter()
            .map(|b| {
                let text = tpl
                    .render(
                        &template::normalize_messages(&b["messages"]),
                        Some(&template::normalize_tools(&b["tools"])),
                        Some(template::Effort::Off),
                        true,
                    )
                    .unwrap();
                tok.encode(&text, true)
            })
            .collect();
        let run = |dec: &mut Decoder, s: &mut Session, i: usize, cuts: Option<&[Range<usize>]>| {
            let ids = &prompts[i];
            let marks: Vec<_> = (0..ids.len())
                .filter(|&j| ids[j] == id("<|im_start|>"))
                .skip(1)
                .take(2)
                .collect();
            s.set_headers(&marks);
            request(&w, dec, s, ids, cfg, cuts)
        };
        // Keep the original token-only policy as a positive control. The
        // fixed policy must actually reuse state and match an ordinary cold run.
        let mut history = |exact: bool| {
            let mut s = Session::default();
            let mut saved = Vec::new();
            let steps = 0..=cases.last().unwrap().0;
            for i in std::iter::once(prompts.len() - 1).chain(steps) {
                if exact {
                    s.match_prefill();
                }
                let warm = run(&mut dec, &mut s, i, None);
                if let Some(&(_, reused)) = cases.iter().find(|&&(step, _)| step == i) {
                    if exact {
                        assert!(warm.stats.reused > 0, "{name} {i}");
                    } else {
                        assert_eq!(warm.stats.reused, reused, "{name} {i}");
                    }
                    saved.push((i, warm, s.marks.chunks.clone()));
                }
            }
            assert_eq!(saved.len(), cases.len());
            saved
        };
        let original = history(false);
        let fixed = history(true);
        for ((i, warm, cuts), (step, fixed, fixed_cuts)) in original.into_iter().zip(fixed) {
            assert_eq!(step, i);
            let mut fresh = Session::default();
            let cold = run(&mut dec, &mut fresh, i, None);
            assert_eq!(cold.stats.reused, 0);
            assert_eq!(fixed_cuts, fresh.marks.chunks);
            let replay = run(&mut dec, &mut Session::default(), i, Some(&cuts));
            let reproduced = cold.tokens != warm.tokens;
            let matched = equal(&warm, &replay);
            let corrected = equal(&fixed, &cold);
            eprintln!(
                "{name} step={i} reused={} original_difference={reproduced} replay_exact={matched} fixed_reuse={} fixed_exact={corrected} cuts={cuts:?}",
                warm.stats.reused, fixed.stats.reused
            );
            failed += usize::from(!reproduced || !matched || !corrected);
        }
    }
    dec.destroy();
    dw.free(&gpu);
    assert_eq!(failed, 0);
}
