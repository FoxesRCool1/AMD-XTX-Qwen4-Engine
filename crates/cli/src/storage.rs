use serde_json::json;
use std::path::PathBuf;

pub(super) fn run(
    args: &[String],
    model_arg: Option<PathBuf>,
    ngram: Option<PathBuf>,
) -> Result<(), String> {
    let json = args.last().is_some_and(|s| s == "--json");
    let words = args[..args.len() - usize::from(json)]
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
    let apply = match words.as_slice() {
        ["storage" | "doctor"] | ["cache", "list" | "clean"] | ["cache", "clean", "--dry-run"] => {
            false
        }
        ["cache", "clean", "--apply"] => true,
        _ => {
            return Err(
                "storage | doctor | cache list | cache clean [--dry-run|--apply] [--json]".into(),
            );
        }
    };
    let mut files = vec![];
    let source = model::model_source(model_arg.is_some());
    let path = model::resolve_model(model_arg);
    if let Ok(p) = &path {
        for (i, p) in model::gguf::shard_paths(p).into_iter().enumerate() {
            files.push((
                p,
                if i == 1 {
                    "required_table"
                } else {
                    "external_weights"
                },
            ));
        }
    }
    let table = model::ngram::resolve(ngram).map_err(|e| e.to_string())?;
    if let Some(p) = &table {
        files.push((p.clone(), "required_table"));
    }
    let mut report = agent::storage::inventory(files, apply).map_err(|e| e.to_string())?;
    report["model_source"] = json!(source);
    let status = path.and_then(|p| {
        if words == ["doctor"] {
            model::Weights::open_with_ngram(p, table.as_deref()).map_err(|e| e.to_string())?;
        }
        Ok(())
    });
    report["model_error"] = json!(status.err());
    if json {
        println!("{report}");
        return Ok(());
    }
    println!("Model via {source}. RAM and VRAM unknown (no live server queried).");
    if let Some(e) = report["model_error"].as_str() {
        println!("{e}");
    }
    for v in report["items"].as_array().unwrap() {
        println!(
            "{} uid={} {} bytes, {} reclaimable, {}  {}",
            v["kind"].as_str().unwrap(),
            v["owner_uid"],
            v["bytes"],
            v["reclaimable_bytes"],
            v["use"].as_str().unwrap(),
            v["path"].as_str().unwrap()
        );
    }
    for w in report["warnings"].as_array().unwrap() {
        println!("Warning: {w}");
    }
    println!(
        "Sessions, unencrypted, in {}",
        report["sessions_in"].as_str().unwrap_or("?")
    );
    for (name, row) in report["categories"].as_object().into_iter().flatten() {
        println!(
            "  {name}: {} files, {} bytes, {} on disk, {} protected, {} reclaimable",
            row["files"],
            row["bytes"],
            row["allocated_bytes"],
            row["protected_bytes"],
            row["reclaimable_bytes"]
        );
    }
    println!(
        "Protected files are never deleted by cache clean. Revisions expire with agent gc --keep N --apply, the \
         text of a session goes with its directory."
    );
    println!(
        "{} file bytes, {} reclaimable, {} removed",
        report["file_bytes"], report["reclaimable_bytes"], report["removed_bytes"]
    );
    Ok(())
}
