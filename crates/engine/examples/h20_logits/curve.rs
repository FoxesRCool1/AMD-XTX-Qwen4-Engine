//! Single-factor exploratory runs. No data from here enters the acceptance gate.
use super::*;
use serde_json::json;
use std::time::Instant;
use template::{ChatTemplate, Effort, normalize_messages};
use tokenizer::Tokenizer;

pub(super) fn run(w: &Weights, d: &mut Decoder, s: &mut Session, n: usize) -> gpu::Result<()> {
    let tok = Tokenizer::from_gguf(&w.model).unwrap();
    let tpl = ChatTemplate::from_gguf(&w.model).unwrap();
    let render = |text: &str, question: Option<&str>, header| {
        let mut messages = vec![json!({"role":"user","content":text})];
        if let Some(q) = question {
            messages.push(json!({"role":"user","content":q}));
        }
        tpl.render(
            &normalize_messages(&json!(messages)),
            None,
            Some(Effort::Off),
            header,
        )
        .unwrap()
    };
    let history = |k| {
        format!(
            "Treat the next exercise independently. Ignore padding.{}\nReady.",
            " pad".repeat(k)
        )
    };
    let text = history(n - tok.encode(&render(&history(0), None, false), true).len());
    let mut main = tok.encode(&render(&text, None, true), true);
    main.truncate(n + 1);
    let labels = ["A", "B"].map(|v| tok.token_id(v).unwrap());
    let stub = render("Ready.", None, false);
    let prompt = |q: &str| {
        let full = render("Ready.", Some(q), true);
        let suffix = full.strip_prefix(&stub).unwrap();
        let ids = tok.encode(suffix, true);
        for (c, id) in ["A", "B"].iter().zip(labels) {
            assert_eq!(
                tok.encode(&format!("{suffix}{c}"), true),
                [&ids[..], &[id]].concat()
            );
        }
        [&main[..n], &ids].concat()
    };
    let natural: [String; 4] =
        serde_json::from_str(&std::io::stdin().lines().next().unwrap().unwrap()).unwrap();
    let cases: [String; 6] =
        serde_json::from_str(&std::io::stdin().lines().next().unwrap().unwrap()).unwrap();
    assert_eq!(
        prompt(&cases[0]),
        tok.encode(&render(&text, Some(&cases[0]), true), true)
    );
    s.clear();
    for replay in [512, 256, 64, 32] {
        s.side_boundary(n - replay);
    }
    let mut g = Gen::start(w, d, s, &main, probe4::settings(false))?;
    while g.phase() == Phase::Prompt {
        g.prompt_step(d, s, usize::MAX)?;
    }
    g.book(s);
    assert_eq!(g.end().unwrap().0 as usize, n);
    let cfg = Settings {
        ckpt_every: 0,
        ..probe4::settings(false)
    };
    for (count, len, replay) in [
        (1, 128, 0),
        (2, 128, 0),
        (4, 128, 0),
        (6, 128, 0),
        (4, 0, 0),
        (4, 32, 0),
        (4, 64, 0),
        (4, 256, 0),
        (4, 128, 32),
        (4, 128, 64),
        (4, 128, 256),
        (4, 128, 512),
    ] {
        d.checkpoint_trim((n - replay) as u32, false);
        let actual = d.checkpoint_at(n as u32).map(|p| n - p as usize);
        let start = Instant::now();
        let mut ids = Vec::new();
        for (i, q) in cases.iter().take(count).enumerate() {
            let item = match len {
                0 => prompt(&natural[i]),
                32 | 64 => {
                    // Short synthetic choice isolates length. Never truncate the full exercise.
                    let q = format!("{}? A) Yes B) No", ["Red", "Blue", "Green", "Gold"][i]);
                    let base = prompt(&q).len() - n;
                    prompt(&format!("{}{q}", "pad ".repeat(len - base)))
                }
                256 => prompt(&q.replacen(" pad", &" pad".repeat(129), 1)),
                _ => prompt(q),
            };
            ids.push(item);
        }
        let lengths: Vec<_> = ids.iter().map(|p| p.len() - n).collect();
        let mut row = json!({"depth":n,"variants":count,"length":len,"actual":lengths,"requested_replay":replay,"replay":actual});
        if actual != Some(replay) || (len != 0 && lengths.iter().any(|&v| v != len)) {
            row["refused"] = json!("unavailable cut or length");
            println!("{row}");
            continue;
        }
        let prompts: Vec<_> = ids.iter().map(Vec::as_slice).collect();
        let split = (n..n + lengths[0] - 1)
            .find(|&j| prompts.iter().any(|p| p[j] != prompts[0][j]))
            .unwrap_or(n + lengths[0] - 1);
        let scores = s.private_group(
            d,
            &prompts,
            split,
            0,
            |d, s, p| {
                let mut child = Gen::start(w, d, s, p, cfg)?;
                while child.phase() == Phase::Prompt {
                    child.prompt_step(d, s, 256)?;
                }
                Ok(())
            },
            |d, s, p, _| {
                let mut child = Gen::start(w, d, s, p, cfg)?;
                while child.phase() == Phase::Prompt {
                    child.prompt_step(d, s, 256)?;
                }
                child.raw_pair(d, labels, false)
            },
        );
        let elapsed = start.elapsed().as_nanos();
        if replay > 64 {
            assert!(matches!(scores, Err(gpu::Error::Missing(_))));
            row["refused"] = json!("replay exceeds 64");
        } else {
            let (z, tr) = scores?;
            assert_eq!(tr.prefix, n);
            row["worker_ns"] = json!(elapsed);
            row["lease_bytes"] = json!(tr.bytes);
            row["scores"] = json!(z);
            row["common"] = json!(split - n);
            if count == 6 {
                let margin = |i: usize| z[i][0] - z[i][1];
                row["symmetric_RFP"] = json!([0, 1, 2].map(|i| (margin(i) - margin(i + 3)) / 2.));
            }
        }
        println!("{row}");
    }
    Ok(())
}
