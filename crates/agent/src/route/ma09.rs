use super::*;

#[test]
fn m25_main_binding_changes_quality_but_keeps_encoder_index() -> Result<()> {
    let policy = Policy::default();
    let mut setup = Setup::default();
    setup.option("--tool-routing", &mut || Ok("blink"))?;
    let shared = Shared::open(&setup, &policy)?;
    let mut r = shared.lock().unwrap();
    // In-memory deterministic encoder. The process test uses Blink weights.
    r.ranker.encoder(None)?;
    r.ranker.wait = Some(Duration::from_secs(30));
    let state = State {
        turn: 1,
        messages: vec![json!({"role":"user","content":"read files"})].into(),
        ..State::default()
    };
    let run =
        |r: &mut Router, model: &str| r.refresh(&policy, &state, &json!({"fingerprint":model}), 0);
    let a = run(&mut r, "a")?;
    let bytes = r.ranker.vector_bytes();
    assert!(bytes > 0);
    let again = run(&mut r, "a")?;
    let b = run(&mut r, "b")?;
    assert_eq!(a["quality"]["key"], again["quality"]["key"]);
    assert_ne!(a["quality"]["key"], b["quality"]["key"]);
    assert_eq!(a["quality"]["encoder_space"], b["quality"]["encoder_space"]);
    assert_eq!(r.ranker.vector_bytes(), bytes);
    assert_eq!(a["embeddings"], 1);
    assert_eq!(b["embeddings"], 0);
    assert_eq!(b["reason"], "start");
    assert_eq!(b["used"], "bm25");
    assert_eq!(b["candidate"]["used"], "blink");
    assert_eq!(b["candidate"]["applied"], false);
    assert_eq!(b["quality"]["calibrated"], false);
    Ok(())
}
