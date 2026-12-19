//! Single-owner benchmark worker. No HTTP listener, user session, tools or text stream.
//! Without the probe4 feature this builds against the original engine for the control.
use engine::decode::{Decoder, seq_room};
use engine::sample::SampleParams;
use engine::spec::{Depth, Gen, Hooks, Phase, Session, Settings};
use gpu::{Gpu, Heap, Result};
use model::Weights;
use serde_json::{Value, json};
use std::hash::{Hash, Hasher};
use std::io::BufRead;
use std::time::Instant;
use template::{ChatTemplate, Effort, normalize_messages};
use tokenizer::Tokenizer;
#[cfg(feature = "probe4")]
#[path = "probe4/group.rs"]
mod group;

fn settings(depth: Depth) -> Settings<'static> {
    Settings {
        n: 8,
        depth,
        params: SampleParams::greedy(),
        eog: &[],
        first_logits: false,
        prompt_window: true,
        prefill: true,
        ckpt_every: 1024,
        ckpt_gen: 0,
        park: 0,
        cancel: None,
        round_log: true,
        suffix: None,
        images: &[],
    }
}

fn render(t: &ChatTemplate, history: &str, question: Option<&str>, header: bool) -> String {
    let mut m = json!([{"role":"user","content":history}]);
    if let Some(q) = question {
        m.as_array_mut()
            .unwrap()
            .push(json!({"role":"user","content":q}));
    }
    t.render(&normalize_messages(&m), None, Some(Effort::Off), header)
        .unwrap()
}

// The completed neutral turn is already resident. Verify the template boundary
// once, then render only the final turn in the timed path.
struct Context {
    tok: Tokenizer,
    template: ChatTemplate,
    main: Vec<u32>,
    stub: String,
}
impl Context {
    fn new(w: &Weights, n: usize) -> Self {
        let tok = Tokenizer::from_gguf(&w.model).unwrap();
        let template = ChatTemplate::from_gguf(&w.model).unwrap();
        let history = |k| {
            format!(
                "Treat the next exercise independently. Ignore padding.{}\nReady.",
                " pad".repeat(k)
            )
        };
        let base = tok
            .encode(&render(&template, &history(0), None, false), true)
            .len();
        let text = history(n - base);
        let prefix = render(&template, &text, None, false);
        let mut main = tok.encode(&prefix, true);
        assert_eq!(main.len(), n);
        let regular = tok.encode(&render(&template, &text, None, true), true);
        assert!(regular.starts_with(&main));
        main.push(regular[n]);
        let stub = render(&template, "Ready.", None, false);
        let c = Self {
            tok,
            template,
            main,
            stub,
        };
        let test = "Check the example.";
        let full = render(&c.template, &text, Some(test), true);
        assert_eq!(c.prompt(test).0, c.tok.encode(&full, true));
        c
    }
    fn prompt(&self, question: &str) -> (Vec<u32>, [u32; 2]) {
        assert!(!question.contains("<|"));
        let rendered = render(&self.template, "Ready.", Some(question), true);
        let tail = rendered
            .strip_prefix(&self.stub)
            .expect("template boundary");
        let ids = self.tok.encode(tail, true);
        let labels = ["A", "B"].map(|s| {
            let extended = self.tok.encode(&format!("{tail}{s}"), true);
            let [id] = extended.strip_prefix(ids.as_slice()).expect("BPE boundary") else {
                panic!("multi-token label")
            };
            assert_eq!(self.tok.encode(s, false), [*id]);
            assert!(!self.tok.special_ids().contains(id));
            *id
        });
        assert_ne!(labels[0], labels[1]);
        let mut prompt = self.main[..self.main.len() - 1].to_vec();
        prompt.extend(ids);
        (prompt, labels)
    }
}

fn anchor<'a>(
    w: &'a Weights,
    ctx: &'a Context,
    d: &mut Decoder,
    s: &mut Session,
    depth: Depth,
) -> Result<Gen<'a>> {
    let mut g = Gen::start(w, d, s, &ctx.main, settings(depth))?;
    while g.phase() == Phase::Prompt {
        g.prompt_step(d, s, usize::MAX)?;
    }
    g.book(s);
    assert_eq!(g.end().unwrap().0 as usize, ctx.main.len() - 1);
    Ok(g)
}

fn follow(mut g: Gen, d: &mut Decoder, s: &mut Session) -> Result<Value> {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    while g.phase() == Phase::Rounds {
        let before = g.produced();
        g.round(d, &mut Hooks::default())?;
        if !g.spec() && g.produced() > before {
            for z in d.logits()? {
                assert!(z.is_finite());
                z.to_bits().hash(&mut h);
            }
        }
    }
    let r = g.finish(s);
    assert_eq!(r.tokens.len(), 8);
    r.tokens.hash(&mut h);
    let rounds: Vec<_> = r
        .stats
        .log
        .iter()
        .map(|l| (l.verified, l.accepted))
        .collect();
    rounds.hash(&mut h);
    Ok(
        json!({"hash":format!("{:016x}",h.finish()),"rounds":rounds,"steps":r.tokens.len(),"cache":r.stats.reused}),
    )
}

fn memory(gpu: &Gpu) -> Value {
    let a = gpu.held(Heap::Device);
    let b = gpu.held(Heap::Bar);
    json!({"bytes":a.bytes+b.bytes,"buffers":a.buffers+b.buffers,"driver":gpu.vram_counter()()})
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let n: usize = args[1].parse().unwrap();
    assert!(matches!(n, 4096 | 32768 | 131072));
    let w = Weights::open(gguf::locate::model_path()).unwrap();
    let c = Context::new(&w, n);
    if args[2] == "audit" {
        for line in std::io::stdin().lock().lines() {
            let q: Value = serde_json::from_str(&line.unwrap()).unwrap();
            let (ids, labels) = c.prompt(q.as_str().unwrap());
            println!("{}", json!({"length":ids.len()-n,"labels":labels}));
        }
        return Ok(());
    }
    let depth = match args[2].as_str() {
        "0" => Depth::Off,
        "2" => Depth::SERVING,
        _ => panic!("depth"),
    };
    let enabled =
        cfg!(feature = "probe4") && std::env::var("CRIMSON_PROBE4").as_deref() == Ok("shadow");
    let gpu = Gpu::new()?;
    assert!(gpu.name.contains("7900 XTX"));
    let (dw, _) = engine::weights::load(&gpu, &w.model, 1 << 30)?;
    let (ctx, hot) = seq_room(262144, true, 1);
    let mut d = Decoder::with_seqs(
        &gpu,
        &dw,
        ctx,
        w.cfg.rms_eps,
        w.cfg.rope_freq_base as f32,
        false,
        true,
        hot,
        false,
        1,
    )?;
    if depth != Depth::Off {
        let ids = engine::spec::shortlist_ids(&c.tok.special_ids(), 40960);
        d.set_shortlist(&ids, engine::spec::SHORTLIST_RING).unwrap();
    }
    let mut s = Session::for_decoder(&d);
    let t = Instant::now();
    let cold = anchor(&w, &c, &mut d, &mut s, depth)?;
    let anchor_ns = t.elapsed().as_nanos();
    let first = follow(cold, &mut d, &mut s)?;
    let mut g = anchor(&w, &c, &mut d, &mut s, depth)?;
    let reference = follow(g, &mut d, &mut s)?;
    assert_eq!(first["hash"], reference["hash"]);
    assert_eq!(reference["cache"], n);
    g = anchor(&w, &c, &mut d, &mut s, depth)?;
    let epoch = std::process::id();
    println!(
        "{}",
        json!({"device":gpu.name,"driver":gpu.driver_version,"depth":n,"ctx":ctx,"hot":d.kv_hot(),
        "kv":"q8","seqs":d.seq_count(),"mtp":depth.drafts(),"chunk":engine::decode::pf_max(),
        "format":format!("{:?}",engine::decode::prefill_format()),"shared":enabled,"raw_pair":enabled,
        "epoch":epoch,"anchor_ns":anchor_ns,"warm":memory(&gpu),"reference":reference})
    );
    // A cancellation travels independently of the synchronous GPU calls.
    // The single controller waits for a release receipt before sending more.
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    };
    let cancelled = Arc::new(AtomicU64::new(0));
    let signal = cancelled.clone();
    let (tx, rx) = mpsc::sync_channel(0);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let req: Value = serde_json::from_str(&line.unwrap()).unwrap();
            if req["epoch"] != epoch {
                break;
            }
            if req["op"] == "cancel" {
                signal.fetch_max(req["ticket"].as_u64().unwrap() + 1, Ordering::Release);
            } else if tx.send(req).is_err() {
                break;
            }
        }
        signal.store(u64::MAX, Ordering::Release);
    });
    for (ticket, req) in rx.into_iter().enumerate() {
        assert_eq!(req["epoch"], epoch);
        assert_eq!(req["ticket"], ticket);

        if req["op"] == "follow" {
            let f = follow(g, &mut d, &mut s)?;
            g = anchor(&w, &c, &mut d, &mut s, depth)?;
            println!(
                "{}",
                json!({"ticket":ticket,"follow":f,"warm":memory(&gpu)})
            );
            continue;
        }
        assert!(enabled);
        #[cfg(feature = "probe4")]
        {
            let stop = || cancelled.load(Ordering::Acquire) > ticket as u64;
            let mut answer = match group::run(&w, &c, &gpu, &mut d, &s, &req, stop) {
                Ok(v) if !stop() => v,
                Ok(_) => json!({"aborted":true,"after":memory(&gpu)}),
                Err(gpu::Error::Missing(e)) if e == "injected abort" => {
                    json!({"aborted":true,"after":memory(&gpu)})
                }
                Err(e) => return Err(e),
            };
            answer["ticket"] = req["ticket"].clone();
            answer["epoch"] = json!(epoch);
            println!("{answer}");
        }
    }
    drop(g);
    s.destroy(&mut d);
    d.destroy();
    dw.free(&gpu);
    Ok(())
}
