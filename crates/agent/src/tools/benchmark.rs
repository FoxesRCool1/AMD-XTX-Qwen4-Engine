//! Reproducible, offline H18 fixture. Time the tool, excluding history and cache hits.
use super::*;

#[tokio::test]
#[ignore = "generates 20,000 distinct source objects, requires H18_OUT"]
async fn search_limit() -> Result<()> {
    let dir = PathBuf::from(std::env::var("H18_OUT")?);
    fs::create_dir(&dir)?;
    let obj = Objects(dir.join("objects"));
    fs::create_dir(&obj.0)?;
    let mut s = State {
        repo_tools: std::env::var_os("H18_REPO_TOOLS").is_some(),
        ..Default::default()
    };
    let policy = Policy {
        repo_tools: s.repo_tools,
        edit: true,
        check: Some("python".into()),
        ..Default::default()
    };
    fs::write(
        dir.join("schemas.json"),
        serde_json::to_vec(&policy.schemas_for(&s))?,
    )?;
    let count = 20_000;
    let size = 64 << 20;
    let mut bytes = 0;
    for i in 0..count {
        let path = format!("src/d{:03}/item{i:05}.rs", i / 100);
        let mut text = format!("// file {i}\n");
        if i + 1 == count {
            text.push_str("fn h18_target() {}\n");
        }
        let len = size / count + usize::from(i < size % count);
        let line = "pub const VALUE: usize = 123456789;\n";
        text.push_str(&line.repeat((len - text.len()) / line.len()));
        text.push_str(&" ".repeat(len - text.len()));
        bytes += text.len();
        s.tree.insert(path, obj.put(text)?);
    }
    assert_eq!((bytes, s.tree.len()), (size, count));
    let mut report = json!({"files":count,"bytes":bytes,"snapshot":fingerprint(&s.tree)});
    let reads = edits::Reads::new();
    for query in ["h18_absent", "h18_target"] {
        let call = Call {
            name: "search".into(),
            arguments: json!({"query":query}).to_string(),
            ..Default::default()
        };
        let args = policy.validate(&s, &call)?;
        let mut ms = Vec::new();
        for n in 0..13 {
            let start = Instant::now();
            let out = execute(
                &obj,
                &mut s,
                &policy,
                &reads,
                &call,
                &args,
                check::Local {
                    staging: &mut check::Staging::default(),
                    prepared: None,
                },
            )
            .await?;
            let elapsed = start.elapsed().as_secs_f64() * 1000.;
            let preview = out["preview"].as_str().unwrap();
            assert_eq!(
                preview.contains("src/d199/item19999.rs"),
                query == "h18_target"
            );
            assert_eq!(preview.contains(query), query == "h18_target");
            assert_eq!(preview.is_empty(), query == "h18_absent");
            if n >= 2 {
                ms.push(elapsed);
            }
            report[query]["preview"] = json!(preview);
        }
        report[query]["ms"] = json!(ms);
        ms.sort_by(f64::total_cmp);
        report[query]["median_ms"] = json!(ms[ms.len() / 2]);
    }
    println!("{report}");
    fs::write(dir.join("search.json"), serde_json::to_vec(&report)?)?;
    Ok(())
}
