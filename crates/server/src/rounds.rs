//! The per-round log of the engine thread (TODO B6).

use engine::spec;
use std::path::Path;

/// The log file of [`Options::round_log`], appended to; `None` (reported, not fatal) if it cannot be
/// opened.
pub fn open(p: &Path) -> Option<std::io::BufWriter<std::fs::File>> {
    append(p)
        .map_err(|e| eprintln!("engine: round log {}: {e}", p.display()))
        .ok()
        .map(std::io::BufWriter::new)
}

fn append(p: &Path) -> std::io::Result<std::fs::File> {
    use std::{
        fs::File,
        io::{ErrorKind, Read},
    };
    if p.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gguf"))
    {
        return Err(ErrorKind::InvalidInput.into());
    }
    let mut options = File::options();
    options.append(true);
    match options.clone().create_new(true).open(p) {
        Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
        other => return other,
    }
    // A projector, table or selected shard can be renamed or aliased.
    // Validate the existing file read-only before requesting write access.
    #[cfg(target_os = "linux")]
    let mut file = artifact::open(p)?;
    #[cfg(not(target_os = "linux"))]
    let mut file = File::open(p)?;
    let mut header = [0; 4];
    if !file.metadata()?.is_file()
        || (file.metadata()?.len() >= 4 && {
            file.read_exact(&mut header)?;
            &header == b"GGUF"
        })
    {
        return Err(ErrorKind::InvalidInput.into());
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        options.open(format!("/proc/self/fd/{}", file.as_raw_fd()))
    }
    #[cfg(not(target_os = "linux"))]
    options.open(p)
}

/// One JSON line per round of `g`: request time (Unix seconds), prompt length, seed, then the
/// fields of [`spec::RoundLog`]. Write errors are reported once per request and otherwise ignored.
pub fn write_rounds(f: &mut impl std::io::Write, prompt: &[u32], seed: u32, g: &spec::Generated) {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    // Parity runs only. Never write reversible token IDs to a normal round log.
    if let Some(path) = std::env::var_os("AMD_ENGINE_TEST_TOKEN_LOG") {
        let row = serde_json::json!({"seed":seed, "prompt_n":prompt.len(), "ids":g.tokens});
        let result = append(Path::new(&path))
            .and_then(|mut file| std::io::Write::write_fmt(&mut file, format_args!("{row}\n")));
        if let Err(e) = result {
            eprintln!("engine: test token log: {e}");
        }
    }
    let r3 = |x: f32| (x as f64 * 1e3).round() / 1e3;
    let mut r = Ok(());
    for l in &g.stats.log {
        let line = serde_json::json!({
            "t": (t * 1e3).round() / 1e3, "prompt_n": prompt.len(), "seed": seed,
            "pos": l.pos, "source": l.source.as_str(),
            "drafted": l.drafted, "verified": l.verified, "accepted": l.accepted,
            "match_k": l.match_k, "region": l.region.map(|r| r.as_str()),
            "margins": l.margins.iter().map(|&m| (m as f64 * 1e4).round() / 1e4).collect::<Vec<_>>(),
            "short_miss": l.short_miss,
            "draft_ms": r3(l.draft_ms), "verify_ms": r3(l.verify_ms), "round_ms": r3(l.round_ms),
        });
        r = r.and_then(|_| writeln!(f, "{line}"));
    }
    if let Err(e) = r.and_then(|_| f.flush()) {
        eprintln!("engine: round log: {e}");
    }
}

#[test]
fn round_log_refuses_weights_even_under_an_alias() {
    use std::{fs, io::Write};
    let root = std::env::temp_dir().join(format!("round-test-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let model = root.join("first.gguf");
    let alias = root.join("data");
    let log = root.join("rounds");
    fs::write(&model, b"GGUF fixture").unwrap();
    fs::hard_link(&model, &alias).unwrap();
    assert!(open(&model).is_none());
    assert!(open(&alias).is_none());
    for _ in 0..2 {
        writeln!(open(&log).unwrap(), "{{}}").unwrap();
    }
    assert_eq!(fs::read(&log).unwrap(), b"{}\n{}\n");
    assert_eq!(fs::read(&model).unwrap(), b"GGUF fixture");
    fs::remove_dir_all(root).unwrap();
}
