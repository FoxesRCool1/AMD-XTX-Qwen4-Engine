//! The language model on the GPU with an image in the sequence (TODO V6): embedding rows through prefill
//! chunks, M-RoPE positions, the MTP input, session reuse by image identity — and that a text prompt gives
//! the same bits on a decoder built with vision as on one built without.
//! `cargo test -p engine --release --test vit_llm -- --ignored --nocapture --test-threads=1`
//!
//! Oracles: the fp32 reference (`Reference::forward_cells`, checked against llama.cpp in
//! `reference/tests/vit_llm.rs`) and llama.cpp's own logits (`tools/vision/refs.sh`). F16 K/V, 65536 cells.

use engine::decode::Decoder;
use engine::sample::SampleParams;
use engine::spec::{Config, Depth, ImageCells, Session, generate_in};
use engine::vit::{Home, Vit};
use engine::weights::load;
use gpu::Gpu;
use reference::{Cells, Logits, Opts, Reference, State, Trace, dump, ops::Act};
use std::path::{Path, PathBuf};
use vision::{Layout, prep};

const CTX: u32 = 65536;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../refs/vision")
}

/// The oracle's sequence: layout, llama.cpp's image rows, its logits behind the last cell.
struct Case {
    name: &'static str,
    l: Layout,
    rows: Vec<f32>,
    llama_last: Vec<f32>,
    px: prep::Pixels,
}

fn case(cfg: &vision::Config, name: &'static str, img: &str, vocab: usize) -> Option<Case> {
    let dir = root().join(name);
    let logits = dump::read(dir.join("logits.bin")).ok()?.f;
    let png = std::fs::read(root().join(format!("img/{img}.png"))).ok()?;
    let u = |o: usize| u32::from_be_bytes(png[o..o + 4].try_into().unwrap());
    let rgb = std::fs::read(root().join(format!("img/{img}.rgb"))).ok()?;
    let px = prep::preprocess(cfg, &rgb, u(16), u(20), 8, 4096);
    let mut l = Layout::default();
    for line in std::fs::read_to_string(dir.join("seq.txt"))
        .unwrap()
        .lines()
    {
        let mut f = line.split_whitespace();
        match f.next() {
            Some("T") => l.text(&f.map(|v| v.parse().unwrap()).collect::<Vec<u32>>()),
            Some("I") => l.image(px.grid),
            _ => panic!("seq.txt: {line}"),
        }
    }
    Some(Case {
        name,
        l,
        rows: dump::read(dir.join("embd.bin")).unwrap().f,
        llama_last: logits[logits.len() - vocab..].to_vec(),
        px,
    })
}

fn config<'a>(n: usize, depth: usize, eog: &'a [u32], images: &'a [ImageCells<'a>]) -> Config<'a> {
    Config {
        n,
        depth: Depth::fixed(depth),
        suffix: None,
        images,
        params: SampleParams::greedy(),
        eog,
        tamper: None,
        first_logits: true,
        prompt_window: true,
        prefill: true,
        ckpt_every: Config::CKPT_EVERY,
        ckpt_gen: 0,
        park: 0,
        on_tokens: None,
        cancel: None,
        round_log: false,
    }
}

fn vision_decoder<'g>(
    g: &'g Gpu,
    dw: &engine::weights::DeviceWeights,
    w: &model::Weights,
    vision: bool,
) -> Decoder<'g> {
    Decoder::with_vision(
        g,
        dw,
        CTX,
        w.cfg.rms_eps,
        w.cfg.rope_freq_base as f32,
        false,
        false,
        CTX,
        vision,
    )
    .unwrap()
}

#[test]
#[ignore = "GPU"]
fn image_prompt() {
    let (Ok(w), Ok(mm)) = (
        model::Weights::open(gguf::locate::model_path()),
        gguf::Model::open(gguf::locate::mmproj_path()),
    ) else {
        return eprintln!("model or mmproj absent, skipped");
    };
    let vcfg = vision::Config::from_gguf(&mm).unwrap();
    let v = w.cfg.vocab;
    let cases: Vec<Case> = [("small100", "small100"), ("wide1000-llm", "wide1000")]
        .into_iter()
        .filter_map(|(n, i)| case(&vcfg, n, i, v))
        .collect();
    if cases.is_empty() {
        return eprintln!("no oracle dumps (tools/vision/refs.sh), skipped");
    }
    let g = Gpu::new().unwrap();
    let (dw, _) = load(&g, &w.model, 1 << 30).unwrap();
    let mut dec = vision_decoder(&g, &dw, &w, true);
    let mut vit = Vit::new(&g, &mm, 1024, Home::Stream).unwrap();
    let eog = [w.cfg.eos];
    let r = Reference::new(
        &w,
        Opts {
            act: Act::F32,
            kv_f16: true,
        },
    );
    let mut text_logits = None;
    for c in &cases {
        let (at, grid) = c.l.images[0];
        let np = c.l.toks.len();
        // the fp32 reference on llama.cpp's rows
        let cells = Cells {
            toks: &c.l.toks,
            pos: &c.l.pos,
            next_pos: c.l.next,
            images: &[(at, &c.rows)],
        };
        let want = r
            .forward_cells(&mut State::new(&w), &cells, Logits::Last, &mut Trace::off())
            .logits;
        let run = |dec: &mut Decoder,
                   sess: &mut Session,
                   toks: &[u32],
                   rows: &[f32],
                   id: u64,
                   n: usize,
                   depth: usize| {
            let images = [ImageCells { at, grid, id, rows }];
            generate_in(&w, dec, sess, toks, None, config(n, depth, &eog, &images)).unwrap()
        };
        // 1. llama.cpp's rows, plain decoding: the text side alone
        let a = run(
            &mut dec,
            &mut Session::default(),
            &c.l.toks,
            &c.rows,
            1,
            1,
            0,
        );
        let la = a.first_logits.unwrap();
        let (kr, kl) = (
            dump::kl_logits(&la, &want),
            dump::kl_logits(&la, &c.llama_last),
        );
        println!(
            "{:>13} {np} cells ({} image): GPU vs fp32 reference KL {kr:.2e} logits rel-L2 {:.2e}, vs llama.cpp {kl:.2e} / {:.2e}; reference vs llama.cpp {:.2e}; top-1 {} / {} / {}",
            c.name,
            grid.tokens(),
            dump::diff(&la, &want).rel_l2,
            dump::diff(&la, &c.llama_last).rel_l2,
            dump::kl_logits(&want, &c.llama_last),
            dump::argmax(&la),
            dump::argmax(&want),
            dump::argmax(&c.llama_last)
        );
        // 2. the GPU tower's rows
        let (rows, _) = vit.encode(&g, &c.px, false).unwrap();
        let b = run(&mut dec, &mut Session::default(), &c.l.toks, &rows, 2, 1, 0);
        let lb = b.first_logits.unwrap();
        println!(
            "{:>13} with the GPU tower's rows: vs fp32 reference KL {:.2e}, vs llama.cpp {:.2e}, logits rel-L2 to llama.cpp {:.2e}",
            "",
            dump::kl_logits(&lb, &want),
            dump::kl_logits(&lb, &c.llama_last),
            dump::diff(&lb, &c.llama_last).rel_l2
        );
        // 3. speculation cannot change the tokens; the MTP cells of image positions feed the drafts
        let plain = run(
            &mut dec,
            &mut Session::default(),
            &c.l.toks,
            &rows,
            2,
            32,
            0,
        );
        let spec = run(
            &mut dec,
            &mut Session::default(),
            &c.l.toks,
            &rows,
            2,
            32,
            3,
        );
        println!(
            "{:>13} 32 tokens: plain = speculative: {}; drafts accepted {} of {}",
            "",
            plain.tokens == spec.tokens,
            spec.stats.accepted,
            spec.stats.drafted
        );
        assert_eq!(
            plain.tokens, spec.tokens,
            "{}: speculation changed the tokens",
            c.name
        );
        // 4. sessions: the same image continues, another image restarts at its first cell
        let mut sess = Session::default();
        let first = run(&mut dec, &mut sess, &c.l.toks, &rows, 2, 8, 3);
        let mut longer = c.l.toks.clone();
        longer.extend(&first.tokens);
        longer.extend([
            198, 248045, 846, 198, 3895, 30, 248046, 198, 248045, 74455, 198,
        ]);
        let cont = run(&mut dec, &mut sess, &longer, &rows, 2, 1, 3);
        let other = run(&mut dec, &mut sess, &longer, &rows, 3, 1, 3);
        // (a fresh session last: it resets the decoder, which ends `sess`)
        let fresh = run(&mut dec, &mut Session::default(), &longer, &rows, 2, 1, 3);
        println!(
            "{:>13} second turn: {} of {} cells reused (same image), {} (another image, its first cell is {at}); logits KL to a fresh session {:.2e} / {:.2e}",
            "",
            cont.stats.reused,
            longer.len(),
            other.stats.reused,
            dump::kl_logits(
                cont.first_logits.as_ref().unwrap(),
                fresh.first_logits.as_ref().unwrap()
            ),
            dump::kl_logits(
                other.first_logits.as_ref().unwrap(),
                fresh.first_logits.as_ref().unwrap()
            )
        );
        assert!(
            cont.stats.reused >= np - 1,
            "{}: the image's cells were not reused",
            c.name
        );
        assert!(
            other.stats.reused <= at,
            "{}: another image reused the first one's cells",
            c.name
        );
        assert_eq!(cont.tokens, fresh.tokens);
        assert_eq!(other.tokens, fresh.tokens);
        assert!(
            kr < 0.1 && dump::kl_logits(&lb, &c.llama_last) < 0.5,
            "{}: logits",
            c.name
        );
        // a text prompt for the comparison below: this case's text cells, the image left out
        if text_logits.is_none() {
            // (eight times over, so that it is long enough for a prefill chunk)
            let text: Vec<u32> = longer
                .iter()
                .copied()
                .filter(|&t| t != vision::IMAGE_PAD)
                .collect();
            let toks: Vec<u32> = text.iter().cycle().take(text.len() * 8).copied().collect();
            let t = generate_in(
                &w,
                &mut dec,
                &mut Session::default(),
                &toks,
                None,
                config(16, 3, &eog, &[]),
            )
            .unwrap();
            text_logits = Some((toks, t.first_logits.unwrap(), t.tokens));
        }
    }
    vit.destroy(&g);
    dec.destroy();
    // 5. for `text_same_bits` (its own device: two decoders do not fit side by side or in a row)
    let (toks, with, tokens) = text_logits.unwrap();
    let mut out: Vec<u8> = (toks.len() as u32).to_le_bytes().to_vec();
    out.extend((tokens.len() as u32).to_le_bytes());
    out.extend(toks.iter().chain(&tokens).flat_map(|t| t.to_le_bytes()));
    out.extend(with.iter().flat_map(|v| v.to_le_bytes()));
    std::fs::write(text_file(), out).unwrap();
    dw.free(&g);
}

fn text_file() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("vit-llm-text.bin")
}

/// A text prompt on a decoder built without vision gives the bits `image_prompt` got for it on the decoder
/// built with vision (prefill chunk, steps, 16 speculative tokens): the M-RoPE form of `attn_prep` with
/// t = y = x is the text form. Runs after `image_prompt` (same process, `--test-threads=1`).
#[test]
#[ignore = "GPU"]
fn text_same_bits() {
    let Ok(b) = std::fs::read(text_file()) else {
        return eprintln!("no text logits from image_prompt, skipped");
    };
    let w = model::Weights::open(gguf::locate::model_path()).unwrap();
    let u = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let (nt, ng) = (u(0) as usize, u(4) as usize);
    let ids: Vec<u32> = (0..nt + ng).map(|i| u(8 + 4 * i)).collect();
    let with: Vec<u32> = b[8 + 4 * (nt + ng)..]
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect();
    let g = Gpu::new().unwrap();
    let (dw, _) = load(&g, &w.model, 1 << 30).unwrap();
    let mut dec = vision_decoder(&g, &dw, &w, false);
    let eog = [w.cfg.eos];
    let t = generate_in(
        &w,
        &mut dec,
        &mut Session::default(),
        &ids[..nt],
        None,
        config(16, 3, &eog, &[]),
    )
    .unwrap();
    let same = t
        .first_logits
        .unwrap()
        .iter()
        .zip(&with)
        .all(|(a, b)| a.to_bits() == *b);
    println!(
        "text prompt of {nt} tokens, decoder without vision against with: logits bit-identical: {same}, tokens equal: {}",
        t.tokens == ids[nt..]
    );
    assert!(
        same && t.tokens == ids[nt..],
        "vision changed a text sequence"
    );
    dec.destroy();
    dw.free(&g);
    std::fs::remove_file(text_file()).ok();
}
