//! Resolve a user-selected file or find a compatible pair in a model directory.

use crate::Weights;
use gguf::locate;
use std::path::{Path, PathBuf};

/// An explicit file bypasses discovery, including for `quant-check` on an unsupported file.
/// Only dedicated model directories are scanned. Never probe arbitrary downloads.
pub fn resolve_model(explicit: Option<PathBuf>) -> Result<PathBuf, String> {
    let path = match explicit {
        Some(path) => selected(path),
        None => default_model()?.map_or_else(locate::find_model, Ok),
    }?;
    let shards = gguf::shard_paths(&path);
    if !shards.contains(&path) {
        return Err(format!("invalid shard number in {}", path.display()));
    }
    for shard in shards {
        if !shard.is_file() {
            return Err(format!(
                "cannot open {}: keep all readable shards beside one another with matching names",
                shard.display()
            ));
        }
    }
    Ok(path)
}

pub fn model_source(explicit: bool) -> &'static str {
    if explicit {
        "--model"
    } else if locate::model_override().is_some() {
        "AMD_ENGINE_MODEL"
    } else {
        "automatic search"
    }
}

fn selected(path: PathBuf) -> Result<PathBuf, String> {
    if path.is_dir() {
        in_dir(&path)?.ok_or_else(|| format!("no model found in {}", path.display()))
    } else {
        Ok(path)
    }
}

/// Benchmark clients can run without local weights. An ambiguous selection still matters
/// because the runner records the hashes of the resolved files.
pub fn default_model() -> Result<Option<PathBuf>, String> {
    if let Some(path) = locate::model_override() {
        return selected(path).map(Some);
    }
    for dir in locate::model_dirs() {
        if let Some(path) = in_dir(&dir)? {
            return Ok(Some(path));
        }
    }
    Ok(locate::model())
}

fn in_dir(dir: &Path) -> Result<Option<PathBuf>, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot scan {}: {e}", dir.display())),
    };
    let mut candidates = Vec::new();
    let mut other = false;
    for entry in entries {
        let path = entry
            .map_err(|e| format!("cannot scan {}: {e}", dir.display()))?
            .path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.ends_with(".gguf") || !path.is_file() {
            continue;
        }
        if name.ends_with("-00001-of-00002.gguf") {
            candidates.push(path);
        } else if !name.contains("mmproj") && !name.starts_with("dflash-") {
            other = true;
        }
    }
    if candidates.is_empty() {
        if !other {
            return Ok(None);
        }
        return Err(format!(
            "no supported first shard in {}. Expected a Qwen4-35B-A3B UD-IQ4_XS pair ending in -00001-of-00002.gguf and -00002-of-00002.gguf",
            dir.display()
        ));
    }
    // With just one pair the caller will verify it on open. Avoid parsing the tokenizer twice.
    let multiple = candidates.len() > 1;
    candidates.sort();
    let mut matches = Vec::new();
    let mut errors = Vec::new();
    for path in candidates {
        let second = gguf::shard_paths(&path).pop().unwrap();
        if !second.is_file() {
            errors.push(format!(
                "missing {}, place it beside the first shard",
                second.display()
            ));
        } else if multiple && let Err(e) = Weights::open(&path) {
            errors.push(format!("{}: {e}", path.display()));
        } else {
            matches.push(path);
        }
    }
    match matches.len() {
        0 => Err(format!(
            "no compatible model in {}. {}",
            dir.display(),
            errors.join(", ")
        )),
        1 => Ok(matches.pop()),
        _ => Err(format!(
            "multiple compatible models in {}. Choose one with --model FILE: {}",
            dir.display(),
            matches
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}
