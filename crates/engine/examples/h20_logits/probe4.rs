//! Independent control. Retokenize every complete chat, prefill from zero
//! through the same cuts and read the full vocabulary after a neutral step.
use super::*;
use serde_json::{Value, json};
use std::time::Instant;
use template::{ChatTemplate, Effort, normalize_messages};
use tokenizer::Tokenizer;

pub(super) fn settings(penalize: bool) -> Settings<'static> {
    let mut params = SampleParams::greedy();
    if penalize {
        params.present = 4.;
        params.n_hist = engine::sample::MAX_HIST as u32;
    }
    Settings {
        n: 1,
        depth: Depth::Off,
        params,
        eog: &[],
        first_logits: true,
        prompt_window: true,
        prefill: true,
        ckpt_every: 1024,
        ckpt_gen: 0,
        park: 0,
        cancel: None,
        round_log: false,
        suffix: None,
        images: &[],
    }
}

fn independent(
    w: &Weights,
    d: &mut Decoder,
    s: &mut Session,
    p: &[u32],
    cuts: [usize; 2],
    labels: [u32; 2],
    penalty: bool,
) -> gpu::Result<([f32; 2], usize)> {
    for cut in cuts {
        s.side_boundary(cut);
    }
    let mut g = Gen::start(w, d, s, p, settings(penalty))?;
    while g.phase() == Phase::Prompt {
        g.prompt_step(d, s, usize::MAX)?;
    }
    while g.phase() == Phase::Rounds {
        g.round(d, &mut Hooks::default())?;
    }
    let done = g.finish(s);
    let z = done.first_logits.unwrap();
    Ok((labels.map(|id| z[id as usize]), done.stats.reused))
}

pub(super) fn check_group(
    w: &Weights,
    d: &mut Decoder,
    s: &mut Session,
    n: usize,
) -> gpu::Result<()> {
    let tok = Tokenizer::from_gguf(&w.model).unwrap();
    let tpl = ChatTemplate::from_gguf(&w.model).unwrap();
    let render = |m: Value, header| {
        tpl.render(&normalize_messages(&m), None, Some(Effort::Off), header)
            .unwrap()
    };
    let history = |k| {
        format!(
            "Treat the next exercise independently. Ignore padding.{}\nReady.",
            " pad".repeat(k)
        )
    };
    let neutral = |k| json!([{"role":"user","content":history(k)}]);
    let pad = n - tok.encode(&render(neutral(0), false), true).len();
    let mut main = tok.encode(&render(neutral(pad), true), true);
    main.truncate(n + 1);
    let views: [String; 4] =
        serde_json::from_str(&std::io::stdin().lines().next().unwrap().unwrap()).unwrap();
    let labels = ["A", "B"].map(|v| tok.token_id(v).unwrap());
    let prompts = views.map(|q| {
        let text = render(
            json!([{"role":"user","content":history(pad)},{"role":"user","content":q}]),
            true,
        );
        let ids = tok.encode(&text, true);
        assert!(ids.starts_with(&main[..n]));
        assert_eq!(ids.len(), n + 128);
        for (c, id) in ["A", "B"].iter().zip(labels) {
            assert_eq!(
                tok.encode(&format!("{text}{c}"), true),
                [&ids[..], &[id]].concat()
            );
        }
        ids
    });
    let split = (n..n + 127)
        .find(|&j| prompts.iter().any(|p| p[j] != prompts[0][j]))
        .unwrap();
    let mut expected = Vec::new();
    for (i, p) in prompts.iter().enumerate() {
        s.clear();
        let start = Instant::now();
        let (cold, reused) = independent(w, d, s, p, [n, split], labels, false)?;
        let cold_ns = start.elapsed().as_nanos();
        assert_eq!(reused, 0);
        let start = Instant::now();
        let (warm, cached) = independent(w, d, s, p, [n, split], labels, false)?;
        let warm_ns = start.elapsed().as_nanos();
        assert_eq!(cached, p.len() - 1);
        assert_eq!(cold, warm);
        let (penalized, _) = independent(w, d, s, p, [n, split], labels, true)?;
        assert_ne!(
            cold, penalized,
            "negative control must show in-place penalties"
        );
        println!(
            "{}",
            json!({"variant":i,"depth":n,"split":split,"cold_ns":cold_ns,"warm_ns":warm_ns,
            "cached":cached,"penalty_seen":true,"scores":cold})
        );
        expected.push(cold);
    }
    let g = start(w, d, s, &main, n, false)?;
    g.book(s);
    let cfg = Settings {
        ckpt_every: 0,
        ..settings(true)
    };
    let prompt_refs = prompts.each_ref().map(Vec::as_slice);
    let (observed, tr) = s.private_group(
        d,
        &prompt_refs,
        split,
        0,
        |d, child, p| {
            let mut g = Gen::start(w, d, child, p, cfg)?;
            while g.phase() == Phase::Prompt {
                g.prompt_step(d, child, 256)?;
            }
            Ok(())
        },
        |d, child, p, _| {
            let mut g = Gen::start(w, d, child, p, cfg)?;
            while g.phase() == Phase::Prompt {
                g.prompt_step(d, child, 256)?;
            }
            g.raw_pair(d, labels, false)
        },
    )?;
    assert_eq!(observed, expected);
    assert_eq!(tr.rewinds, 3);
    println!(
        "{}",
        json!({"depth":n,"independent":true,"max_abs":0,"rewinds":tr.rewinds})
    );
    Ok(())
}
