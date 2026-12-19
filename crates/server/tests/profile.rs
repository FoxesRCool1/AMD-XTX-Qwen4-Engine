//! Exercise startup exactly as a user would, without opening a GPU or a network listener.
use model::gguf::{locate, shard_paths};
use serde_json::Value;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::symlink;
#[cfg(windows)]
use std::os::windows::fs::symlink_file as symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("profile-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        fs::create_dir(path.join("models")).unwrap();
        Self(path)
    }

    fn server(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_crimson-server"));
        cmd.current_dir(&self.0)
            .arg("--print-config")
            .env("HOME", &self.0)
            .env("XDG_DATA_HOME", self.0.join("share"));
        for k in [
            "AMD_ENGINE_MODEL",
            "AMD_ENGINE_NGRAM",
            "AMD_ENGINE_VRAM_CAP_MIB",
            "AMD_ENGINE_DEVICE_KEEP_MIB",
            "PF_F16",
            "PF_MAX_TOK",
            "KV_HOT",
            "KV_SLOTS",
        ] {
            cmd.env_remove(k);
        }
        cmd
    }

    fn pair(&self, name: &str, source: &Path) -> PathBuf {
        let first = self.0.join(format!("models/{name}-00001-of-00002.gguf"));
        for (src, dst) in shard_paths(source).iter().zip(shard_paths(&first)) {
            symlink(src, dst).unwrap();
        }
        first
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn config(cmd: &mut Command) -> Value {
    let output = cmd.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn error(cmd: &mut Command) -> String {
    let output = cmd.output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn invalid_ngram_selection_fails_before_gpu_startup() {
    let dir = Folder::new("bad-table");
    for bad in ["missing.gguf", "", "models"] {
        assert!(error(dir.server().env("AMD_ENGINE_NGRAM", bad)).contains("n-gram"));
    }
    assert!(error(dir.server().arg("--ngram")).contains("needs a value"));
    assert!(error(dir.server().args(["--ngram", "one", "--ngram", "two"])).contains("duplicate"));
}

#[test]
fn selected_table_is_reported_without_disclosing_paths_or_changing_profile() {
    let Some(source) = locate::model().and_then(|p| std::path::absolute(p).ok()) else {
        return;
    };
    let dir = Folder::new("table");
    let first = dir.pair("custom", &source);
    let table = dir.0.join("secret-table.gguf_file");
    symlink(&shard_paths(&first)[1], &table).unwrap();
    let stock = config(&mut dir.server());
    assert_eq!(stock["ngram"]["source"], "bundled");
    let mut selected = config(dir.server().env("AMD_ENGINE_NGRAM", &table));
    assert_eq!(selected["ngram"]["source"], "replacement");
    assert!(!selected["ngram"].to_string().contains("secret-table"));
    assert!(selected["ngram"]["file_sha256"].is_null());
    let explicit = config(
        dir.server()
            .env("AMD_ENGINE_NGRAM", "missing")
            .arg("--ngram")
            .arg(&table),
    );
    assert_eq!(explicit, selected);
    selected["ngram"]["source"] = "bundled".into();
    assert_eq!(selected, stock);
    assert!(
        error(
            dir.server()
                .env("AMD_ENGINE_NGRAM", &table)
                .args(["--ngram", "bad"])
        )
        .contains("bad")
    );
    assert!(error(dir.server().arg("--ngram").arg(&first)).contains("exactly one"));
}

#[test]
fn incomplete_and_incompatible_files_do_not_trigger_fallback() {
    let dir = Folder::new("incomplete");
    let models = dir.0.join("models");
    let downloads = dir.0.join("Downloads");
    fs::create_dir(&downloads).unwrap();
    fs::write(downloads.join(locate::MODEL_FILE), b"unrelated").unwrap();
    fs::write(models.join("a-00001-of-00002.gguf"), b"broken").unwrap();
    assert!(error(&mut dir.server()).contains("missing models/a-00002-of-00002.gguf"));
    fs::write(models.join("a-00002-of-00002.gguf"), b"broken").unwrap();
    assert!(error(&mut dir.server()).contains("not a GGUF file"));
    assert!(
        error(dir.server().arg("--model").arg("missing.gguf")).contains("cannot open missing.gguf")
    );
}

#[test]
fn renamed_pair_uses_verified_profile_and_field_overrides() {
    let Some(source) = locate::model().and_then(|p| std::path::absolute(p).ok()) else {
        return;
    };
    let dir = Folder::new("profile");
    let first = dir.pair("custom", &source);
    let models = first.parent().unwrap();
    for file in [
        "mmproj.gguf",
        "dflash-model.gguf",
        "bad-00001-of-00002.gguf",
        "bad-00002-of-00002.gguf",
    ] {
        fs::write(models.join(file), b"broken").unwrap();
    }
    let defaults = config(&mut dir.server());
    assert_eq!(defaults["model"], "models/custom-00001-of-00002.gguf");
    assert_eq!(defaults["profile"], "Qwen4-35B-A3B UD-IQ4_XS");
    assert_eq!(defaults["ctx"], 131072);
    assert_eq!(defaults["kv"], "q8_0");
    assert_eq!(defaults["prefill_format"], "f16");
    assert_eq!(defaults["spec_depth"], 2);
    assert_eq!(defaults["shortlist"], 40960);
    assert_eq!(defaults["sampling"]["plain"]["presence_penalty"], 1.5);
    assert_eq!(
        defaults["sampling"]["plain_forced_call"]["presence_penalty"],
        0.0
    );

    let custom = config(
        dir.server()
            .args("--ctx 65536 --temp 0 --park 0 --no-margins".split_whitespace()),
    );
    assert_eq!(custom["kv"], "f16");
    assert_eq!(custom["prefill_format"], "f16");
    assert_eq!(custom["sampling"]["thinking"]["temperature"], 0.0);
    assert_eq!(custom["sampling"]["plain"]["temperature"], 0.0);
    assert_eq!(
        custom["sampling"]["plain"]["top_p"],
        defaults["sampling"]["plain"]["top_p"]
    );
    assert_eq!(custom["spec_depth"], 2);
    assert!(custom["margins"].is_null());
    assert_eq!(custom["park"], 0);

    assert!(error(dir.server().args(["--alias", "--no-tools-note"])).contains("needs a value"));
    let pinned = config(
        dir.server()
            .env("PF_F16", "f16")
            .arg("--model")
            .arg(models)
            .args("--ctx 65536 --kv q8 --prefill split --spec 0 --no-suffix".split_whitespace())
            .args(["--alias", "no-tools-note", "--presence-penalty", "0.5"]),
    );
    assert_eq!(pinned["kv"], "q8_0");
    assert_eq!(pinned["prefill_format"], "split");
    assert_eq!(pinned["spec_depth"], 0);
    assert_eq!(pinned["mtp_active"], false);
    assert_eq!(pinned["mtp_block"], "disabled");
    assert_eq!(pinned["model_source"], "--model");
    assert_eq!(pinned["shortlist"], 0);
    assert!(pinned["suffix"].is_null());
    assert_eq!(pinned["alias"], "no-tools-note");
    assert_eq!(pinned["no_tools_note"], false);
    assert_eq!(
        pinned["sampling"]["plain_forced_call"]["presence_penalty"],
        0.5
    );
}

#[test]
fn explicit_file_beats_environment_and_ambiguity() {
    let Some(source) = locate::model().and_then(|p| std::path::absolute(p).ok()) else {
        return;
    };
    let dir = Folder::new("choice");
    let first = dir.pair("custom", &source);
    let second = dir.pair("other", &source);
    let message = error(&mut dir.server());
    assert!(
        message.contains("--model FILE")
            && message.contains("custom-")
            && message.contains("other-")
    );
    let env = config(dir.server().env("AMD_ENGINE_MODEL", &second));
    assert_eq!(env["model"], second.to_str().unwrap());
    let cli = config(
        dir.server()
            .env("AMD_ENGINE_MODEL", &second)
            .arg("--model")
            .arg(&first),
    );
    assert_eq!(cli["model"], first.to_str().unwrap());
    assert!(
        error(dir.server().env("AMD_ENGINE_MODEL", "missing.gguf"))
            .contains("cannot open missing.gguf")
    );
}

#[test]
fn explicit_incomplete_pair_beats_a_real_alternative() {
    let Some(source) = locate::model().and_then(|p| std::path::absolute(p).ok()) else {
        return;
    };
    let dir = Folder::new("source");
    dir.pair("complete", &source);
    let broken = dir.0.join("模型 ü-00001-of-00002.gguf");
    symlink(&source, &broken).unwrap();
    let msg = error(dir.server().arg("--model").arg(broken));
    assert!(msg.contains("模型 ü-00002-of-00002.gguf") && msg.contains("beside"));
    let auto = config(dir.server().env("AMD_DECISION", "auto").args([
        "--offline",
        "--seqs",
        "1",
        "--host-cache-budget",
        "1",
    ]));
    assert!(auto["decision_fallback"].is_string());
    assert_eq!(auto["offline"], true);
    assert_eq!(auto["seqs"], 1);
    assert!(error(dir.server().env("AMD_DECISION", "enforce")).contains("requires"));
}

#[test]
fn memory_limits_validate_before_upload_and_cli_wins() {
    let Some(source) = locate::model().and_then(|p| std::path::absolute(p).ok()) else {
        return;
    };
    let dir = Folder::new("memory-limits");
    dir.pair("model", &source);
    let cap = "AMD_ENGINE_VRAM_CAP_MIB";
    let keep = "AMD_ENGINE_DEVICE_KEEP_MIB";
    assert_eq!(config(&mut dir.server())["device_keep_bytes"], 256u64 << 20);
    let cfg = config(dir.server().env(cap, "16384").env(keep, "64"));
    assert_eq!(cfg["vram_cap_bytes"], 16384u64 << 20);
    assert_eq!(cfg["device_keep_bytes"], 64u64 << 20);
    let cfg = config(
        dir.server()
            .env(cap, "bad")
            .args(["--vram-cap-mib", "20480"]),
    );
    assert_eq!(cfg["vram_cap_bytes"], 20480u64 << 20);
    for key in [cap, keep] {
        for value in ["", "-1", "0", "262145", "18446744073709551615"] {
            assert!(error(dir.server().env(key, value)).contains(key));
        }
    }
    assert!(error(dir.server().env(keep, "63")).contains(keep));
}
