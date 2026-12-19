//! No sampler on score arms. The reference uses the same chunk boundaries
//! but rebuilds the shared portion from the original slots for each branch.
use super::*;

pub(super) fn run(
    w: &Weights,
    c: &Context,
    gpu: &Gpu,
    d: &mut Decoder,
    s: &Session,
    req: &Value,
    stop: impl Fn() -> bool,
) -> Result<Value> {
    let check = || {
        if stop() {
            Err(gpu::Error::Missing("injected abort".into()))
        } else {
            Ok(())
        }
    };
    check()?;
    let t = Instant::now();
    let op = req["op"].as_str().unwrap();
    let shared = matches!(op, "shared" | "shared_text" | "fork");
    let full = op == "reference";
    let text = matches!(op, "shared_text" | "text" | "serial");
    assert!(matches!(
        op,
        "shared" | "shared_text" | "fork" | "reference" | "single" | "text" | "serial"
    ));
    let before = memory(gpu);
    gpu.reset_allocation_peaks();
    let queries = req["questions"].as_array().unwrap();
    assert_eq!(queries.len(), if op == "serial" { 1 } else { 4 });
    let n = c.main.len() - 1;
    let items: Vec<_> = queries
        .iter()
        .map(|q| c.prompt(q.as_str().unwrap()))
        .collect();
    let labels = items[0].1;
    let ids: Vec<_> = items
        .iter()
        .map(|(p, l)| {
            assert_eq!(*l, labels);
            assert_eq!(p.len(), n + 128);
            p.as_slice()
        })
        .collect();
    let split = if matches!(op, "serial" | "text" | "fork") {
        n
    } else {
        (n..n + 127)
            .find(|&j| ids.iter().any(|p| p[j] != ids[0][j]))
            .unwrap_or(n + 127)
    };
    let render_ns = t.elapsed().as_nanos();
    let mut scores = Vec::new();
    let mut traces = Vec::new();
    let eog = ["<|im_end|>", "<|endoftext|>"].map(|v| c.tok.token_id(v).unwrap());
    let cfg = Settings {
        ckpt_every: 0,
        eog: &eog,
        ..settings(Depth::Off)
    };
    let mut count = 0;
    for prompts in ids.chunks(if shared { 4 } else { 1 }) {
        check()?;
        let (mut rows, tr) = s.private_group(
            d,
            prompts,
            split,
            if text { 8 } else { 0 },
            |d, child, p| {
                let mut g = Gen::start(w, d, child, p, cfg)?;
                while g.phase() == Phase::Prompt {
                    check()?;
                    g.prompt_step(d, child, 256)?;
                }
                assert_eq!(g.end().unwrap().0 as usize, split);
                Ok(())
            },
            |d, child, p, _| {
                let t = Instant::now();
                let mut g = Gen::start(w, d, child, p, cfg)?;
                assert_eq!(g.end().unwrap().0 as usize, split);
                while g.phase() == Phase::Prompt {
                    check()?;
                    g.prompt_step(d, child, 256)?;
                }
                check()?;
                let prefill_ns = t.elapsed().as_nanos();
                let t = Instant::now();
                let mut v = if text {
                    while g.phase() == Phase::Rounds {
                        check()?;
                        g.round(d, &mut Hooks::default())?;
                    }
                    let r = g.finish(child);
                    let bytes = c.tok.decode(&r.tokens);
                    let val = String::from_utf8_lossy(&bytes);
                    let answer = val
                        .trim_end_matches(
                            ["<|im_end|>", "<|endoftext|>"]
                                .iter()
                                .find(|x| val.ends_with(**x))
                                .copied()
                                .unwrap_or(""),
                        )
                        .trim();
                    json!({"answer":(r.eog && matches!(answer,"A"|"B")).then_some(answer),
                    "generated":r.tokens.len(),"finish":if r.eog {"stop"}else{"length"}})
                } else {
                    let z = g.raw_pair(d, labels, full)?;
                    json!({"scores":z,"generated":0,"finish":"score"})
                };
                v["head_ns"] = json!(t.elapsed().as_nanos());
                v["prefill_ns"] = json!(prefill_ns);
                count += 1;
                if req["cancel_after"] == count {
                    return Err(gpu::Error::Missing("injected abort".into()));
                }
                Ok(v)
            },
        )?;
        scores.append(&mut rows);
        traces.push(json!({"main":tr.main,"fork":tr.fork,"split":tr.split,"pages":tr.pages,"bytes":tr.bytes,
            "copied":tr.copied,"reserve_ns":tr.reserve_ns,"enter_ns":tr.enter_ns,"common_ns":tr.common_ns,
            "freeze_ns":tr.freeze_ns,"rewinds":tr.rewinds,"rewind_ns":tr.rewind_ns,"release_ns":tr.release_ns}));
    }
    let peak = gpu.held(Heap::Device).peak + gpu.held(Heap::Bar).peak;
    Ok(
        json!({"rows":scores,"leases":traces,"before":before,"after":memory(gpu),"peak":peak,
        "render_ns":render_ns,"worker_ns":t.elapsed().as_nanos(),"labels":labels,"suffix":ids.iter().map(|p|p.len()-n).collect::<Vec<_>>()}),
    )
}
