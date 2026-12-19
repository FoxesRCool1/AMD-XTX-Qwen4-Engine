use super::*;
use crate::spec::{Config, Depth, Session, generate_in};

thread_local! {
    pub(super) static FAIL_NEXT_RECORD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Fail recording after a real host-block swap, without faulting the GPU.
#[test]
#[ignore = "needs the GPU"]
fn park_live_propagates_recording_failure() {
    let w = model::Weights::open(gguf::locate::model_path()).unwrap();
    let g = Gpu::new().unwrap();
    let before = g.held(Heap::Host);
    let (dw, _) = crate::weights::load(&g, &w.model, 1 << 30).unwrap();
    let mut dec = Decoder::with_tier(
        &g,
        &dw,
        65536,
        w.cfg.rms_eps,
        w.cfg.rope_freq_base as f32,
        false,
        true,
        4096,
    )
    .unwrap();
    let mut sess = Session::default();
    let cfg = Config {
        n: 1,
        depth: Depth::Off,
        params: SampleParams::greedy(),
        eog: &[],
        tamper: None,
        first_logits: false,
        prompt_window: true,
        prefill: true,
        ckpt_every: Config::CKPT_EVERY,
        ckpt_gen: 0,
        park: Config::PARK,
        on_tokens: None,
        cancel: None,
        round_log: false,
        suffix: None,
        images: &[],
    };
    // One cell past the ring, behind a plain step so the checkpoint needs no draft.
    generate_in(&w, &mut dec, &mut sess, &[42; 4097], None, cfg).unwrap();
    let old = dec.hosts[0].addr;
    FAIL_NEXT_RECORD.set(true);
    let err = sess.park_live(&mut dec, Config::PARK).unwrap_err();
    assert!(matches!(err, gpu::Error::DeviceLost(ref m) if m == "injected recording failure"));
    assert_ne!(dec.hosts[0].addr, old);
    assert!(dec.cmd.is_none());
    assert_eq!(sess.parked(), 0);
    sess.destroy(&mut dec);
    dec.destroy();
    dw.free(&g);
    assert_eq!(g.held(Heap::Host).bytes, before.bytes);
    assert_eq!(g.held(Heap::Host).buffers, before.buffers);
}
