//! SWARM opt-in regression. Run alone with PF_MAX_TOK=1024, on one free card.
use engine::decode::Decoder;
use engine::sample::SampleParams;
use engine::spec::swarm::{Hint, Reference};
use engine::spec::{Config, Depth, Generated, Session, generate_in};

fn ask(
    w: &model::Weights,
    d: &mut Decoder,
    s: &mut Session,
    ids: &[u32],
    hint: Option<Hint>,
) -> Generated {
    s.set_swarm(hint);
    generate_in(
        w,
        d,
        s,
        ids,
        None,
        Config {
            n: 8,
            depth: Depth::SERVING,
            params: SampleParams::greedy(),
            eog: &[],
            first_logits: true,
            prefill: true,
            prompt_window: true,
            ckpt_every: 2048,
            ckpt_gen: 256,
            park: 3,
            on_tokens: None,
            cancel: None,
            tamper: None,
            round_log: false,
            suffix: None,
            images: &[],
        },
    )
    .unwrap()
}

fn hint(branch: u8) -> Hint {
    Hint {
        shadow: false,
        workflow: 9,
        branch,
        soon: branch == b'P',
        parent: None,
        previous: None,
        finished: vec![],
        fork_at: None,
    }
}

#[track_caller]
fn equal(a: &Generated, b: &Generated) {
    assert_eq!(a.tokens, b.tokens);
    let bits = |g: &Generated| {
        g.first_logits
            .as_ref()
            .unwrap()
            .iter()
            .map(|x| x.to_bits())
            .collect::<Vec<_>>()
    };
    let diff = bits(a)
        .iter()
        .zip(bits(b))
        .filter(|(x, y)| **x != *y)
        .count();
    assert_eq!(diff, 0, "first logits changed, reused {}", a.stats.reused);
}

#[test]
#[ignore = "SWARM, requires one free GPU and the model"]
fn swarm_fork_and_return() {
    let w = model::Weights::open(gguf::locate::model_path()).unwrap();
    let gpu = gpu::Gpu::new().unwrap();
    let (dw, _) = engine::weights::load(&gpu, &w.model, 1 << 30).unwrap();
    // Two seats with a forced handover boundary. Keep prefill arithmetic
    // identical, including the first 5 full chunks in each solo reference.
    let mut dec = Decoder::with_seqs(
        &gpu,
        &dw,
        65536,
        w.cfg.rms_eps,
        w.cfg.rope_freq_base as f32,
        false,
        true,
        4096,
        false,
        2,
    )
    .unwrap();
    dec.set_host_cache_budget(Some(4 << 30)).unwrap();
    // Keep the first reference cold. A previous wrap must not change its replay.
    let root = vec![42; 6403];
    let mut s = Session::for_decoder(&dec);
    let control = ask(&w, &mut dec, &mut s, &root, None);
    s.destroy(&mut dec);
    for residue in 0..4 {
        let at = 5120 + residue;
        let mut child = root.clone();
        child[at..].fill(51 + residue as u32);
        let mut solo = Session::for_decoder(&dec);
        let reference = ask(&w, &mut dec, &mut solo, &child, None);
        solo.destroy(&mut dec);
        let mut sess = Session::for_decoder(&dec);
        let mut parent = hint(b'P');
        parent.fork_at = Some(at);
        let p = ask(&w, &mut dec, &mut sess, &root, Some(parent));
        equal(&p, &control);
        let trace = p.stats.swarm.unwrap();
        assert_eq!(trace.checkpoint, Some(5120));
        let mut fork = hint(b'A');
        fork.parent = Some(Reference {
            branch: b'P',
            generation: trace.generation,
        });
        let a = ask(&w, &mut dec, &mut sess, &child, Some(fork));
        assert!(a.stats.forked);
        assert_eq!((a.stats.prefix, a.stats.reused), (at, 5120));
        equal(&a, &reference);
        let mut join = hint(b'P');
        join.soon = false;
        let back = ask(&w, &mut dec, &mut sess, &root, Some(join));
        assert_eq!(back.stats.reused, root.len() - 1);
        equal(&back, &control);
        sess.destroy(&mut dec);
    }
    dec.destroy();
    dw.free(&gpu);
}

#[test]
#[ignore = "SWARM, requires one free GPU and the model"]
fn swarm_parked_source() {
    let w = model::Weights::open(gguf::locate::model_path()).unwrap();
    let gpu = gpu::Gpu::new().unwrap();
    let (dw, _) = engine::weights::load(&gpu, &w.model, 1 << 30).unwrap();
    let mut dec = Decoder::with_seqs(
        &gpu,
        &dw,
        65536,
        w.cfg.rms_eps,
        w.cfg.rope_freq_base as f32,
        false,
        true,
        4096,
        false,
        1,
    )
    .unwrap();
    dec.set_host_cache_budget(Some(4 << 30)).unwrap();
    let mut s = Session::for_decoder(&dec);
    let parent = vec![42; 7001];
    let mut child = parent.clone();
    child[5201..].fill(53);
    let solo = ask(&w, &mut dec, &mut s, &child, None);
    s.destroy(&mut dec);
    let mut s = Session::for_decoder(&dec);
    let mut h = hint(b'P');
    h.fork_at = Some(5201);
    let root = ask(&w, &mut dec, &mut s, &parent, Some(h));
    let b = ask(&w, &mut dec, &mut s, &[43; 5200], Some(hint(b'B')));
    assert!(b.stats.parked);
    let mut c = hint(b'C');
    c.parent = Some(Reference {
        branch: b'P',
        generation: root.stats.swarm.as_ref().unwrap().generation,
    });
    c.finished.push(Reference {
        branch: b'B',
        generation: b.stats.swarm.unwrap().generation,
    });
    let branch = ask(&w, &mut dec, &mut s, &child, Some(c));
    assert!(branch.stats.unparked);
    assert_eq!(branch.stats.reused, 5120);
    assert_eq!(branch.stats.evicted, 0);
    assert_eq!(s.parked(), 1);
    equal(&branch, &solo);
    let mut p = hint(b'P');
    p.finished.push(Reference {
        branch: b'C',
        generation: branch.stats.swarm.unwrap().generation,
    });
    let back = ask(&w, &mut dec, &mut s, &parent, Some(p));
    assert_eq!(back.stats.reused, parent.len() - 1);
    equal(&root, &back);
    s.destroy(&mut dec);
    dec.destroy();
    dw.free(&gpu);
}
