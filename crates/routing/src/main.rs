//! JSON lines for the offline runner. Training and evaluation use the ranking the agent uses.
use anyhow::{Context, Result, bail, ensure};
use routing::{Access, Entry, Mode, Ranker, Registry, catalog::Catalog, features, select};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::{BufRead, Write};
use std::path::Path;
use std::time::{Duration, Instant};

const USAGE: &str = "\
tool-routing rank CATALOG [--assets DIR] [--bundle DIR] [--features]
    stdin, one JSON object per line: {\"query\", \"mode\", \"k\", \"budget\", \"sources\"}
tool-routing bench CATALOG --sizes 10,100,1000 [--assets DIR] [--mode hybrid]
tool-routing show CATALOG [--features]    tools, aliases, hashes, schema sizes, optional functions";

fn rss(field: &str) -> Option<f64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = s.lines().find(|l| l.starts_with(field))?;
    Some(line.split_whitespace().nth(1)?.parse::<f64>().ok()? / 1024.)
}

struct Args {
    catalog: String,
    assets: Option<String>,
    bundle: Option<String>,
    sizes: Vec<usize>,
    mode: Mode,
    features: bool,
}

fn args(list: &[String]) -> Result<Args> {
    let mut a = Args {
        catalog: list.first().context(USAGE)?.clone(),
        assets: None,
        bundle: None,
        sizes: vec![10, 100, 1000, 10000],
        mode: Mode::Hybrid,
        features: false,
    };
    let mut it = list[1..].iter();
    while let Some(key) = it.next() {
        if key == "--features" {
            a.features = true;
            continue;
        }
        let v = it.next().context("missing value")?;
        match key.as_str() {
            "--assets" => a.assets = Some(v.clone()),
            "--bundle" => a.bundle = Some(v.clone()),
            "--mode" => a.mode = Mode::parse(v)?,
            "--sizes" => {
                a.sizes = v
                    .split(',')
                    .map(|s| Ok(s.parse()?))
                    .collect::<Result<_>>()?
            }
            _ => bail!("unknown option {key}\n{USAGE}"),
        }
    }
    Ok(a)
}

fn registry(catalog: &Catalog) -> Result<(Registry, Access)> {
    let mut r = Registry::default();
    let mut access = Access::default();
    for s in &catalog.servers {
        r.replace(&s.name, s.tools.clone())?;
        access.sources.insert(s.name.clone());
    }
    Ok((r, access))
}

fn rank(a: &Args) -> Result<()> {
    let (mut reg, all) = registry(&Catalog::read(Path::new(&a.catalog))?)?;
    let snap = reg.snapshot();
    let mut ranker = Ranker::default();
    ranker.wait = Some(Duration::from_secs(5));
    if let Some(dir) = &a.assets {
        ranker.encoder(Some(dir.into()))?;
    }
    if let Some(dir) = &a.bundle {
        ranker.bundle(Path::new(dir));
    }
    let none = BTreeSet::new();
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let v: Value = serde_json::from_str(&line?)?;
        let query = v["query"].as_str().context("query")?;
        let mode = Mode::parse(v["mode"].as_str().unwrap_or("hybrid"))?;
        let mut access = all.clone();
        if let Some(list) = v["sources"].as_array() {
            access.sources = list
                .iter()
                .filter_map(|s| Some(s.as_str()?.to_owned()))
                .collect();
        }
        let limits = select::Limits {
            k: v["k"].as_u64().unwrap_or(5) as usize,
            budget: v["budget"].as_u64().unwrap_or(1 << 20) as usize,
        };
        let start = Instant::now();
        let ranking = ranker.rank(&snap, &access, query, mode);
        let threshold = (ranking.used == Mode::Adaptive)
            .then(|| ranker.head().map(|h| h.threshold))
            .flatten();
        let chosen = select::select(&ranking, &none, &none, limits, threshold, |id| {
            snap.get(id).map_or(0, |e| e.estimate())
        });
        let us = start.elapsed().as_secs_f64() * 1e6;
        let q = features::Query::new(query, &ranking.tools);
        let rows: Vec<_> = ranking
            .tools
            .iter()
            .map(|r| {
                let e = snap.get(&r.id).unwrap();
                let mut row = json!({"id":r.id,"tokens":e.estimate(),"exact":r.exact,
                    "bm25":r.bm25,"cosine":r.cosine,"fused":r.fused,"probability":r.probability});
                if a.features {
                    row["features"] = json!(q.row(e, r));
                }
                row
            })
            .collect();
        writeln!(
            out,
            "{}",
            json!({"used":ranking.used,"fallback":ranking.fallback,"us":us,
                "selection":chosen,"ranked":rows})
        )?;
    }
    Ok(())
}

/// Enlarge the reviewed catalog with renamed copies. Good for time and memory, not recall.
fn bench(a: &Args) -> Result<()> {
    let catalog = Catalog::read(Path::new(&a.catalog))?;
    let tools: Vec<Entry> = catalog
        .servers
        .iter()
        .flat_map(|s| s.tools.clone())
        .collect();
    ensure!(!tools.is_empty(), "empty catalog");
    let words: Vec<String> = tools
        .iter()
        .flat_map(|t| routing::text::tokens(&t.description))
        .collect();
    for &size in &a.sizes {
        let before = rss("VmRSS:");
        let list = (0..size)
            .map(|i| {
                let mut t = tools[i % tools.len()].clone();
                let copy = i / tools.len();
                if copy > 0 {
                    t.name = format!("{}_{copy}", &t.name[..t.name.len().min(50)]);
                    t.description =
                        format!("{} {}", t.description, words[(i * 7919) % words.len()]);
                }
                t.namespace = "bench".into();
                t.name = format!("{}_{}", &t.name[..t.name.len().min(54)], i);
                t.seal("bench", true)
            })
            .collect::<Result<Vec<_>>>()?;
        let mut reg = Registry::default();
        reg.replace("bench", list)?;
        let snap = reg.snapshot();
        let access = Access {
            sources: ["bench".into()].into(),
            ..Default::default()
        };
        let mut ranker = Ranker::default();
        ranker.wait = Some(Duration::from_secs(10));
        if let Some(dir) = a.assets.as_ref().filter(|_| a.mode.encoder()) {
            ranker.encoder(Some(dir.into()))?;
        }
        if let Some(dir) = &a.bundle {
            ranker.bundle(Path::new(dir));
        }
        // About 64 tokens of ordinary request text.
        let query = |n: usize| {
            let mut s = String::from("please look at request");
            for j in 0..40 {
                s.push(' ');
                s.push_str(&words[(n * 31 + j * 17) % words.len()]);
            }
            s
        };
        let start = Instant::now();
        let warm = ranker.rank(&snap, &access, &query(0), a.mode);
        let build = start.elapsed();
        let none = BTreeSet::new();
        let mut us = vec![];
        for n in 1..=600 {
            let q = query(n);
            let start = Instant::now();
            let r = ranker.rank(&snap, &access, &q, a.mode);
            let s = select::select(&r, &none, &none, select::Limits::default(), None, |id| {
                snap.get(id).map_or(0, |e| e.estimate())
            });
            std::hint::black_box(s);
            if n > 100 {
                us.push(start.elapsed().as_secs_f64() * 1e6);
            }
        }
        us.sort_by(f64::total_cmp);
        println!(
            "{}",
            json!({"tools":size,"mode":a.mode,"used":warm.used,"fallback":warm.fallback,
                "build_ms":build.as_secs_f64()*1e3,"p50_us":us[us.len()/2],
                "p95_us":us[us.len()*95/100],"p99_us":us[us.len()*99/100],
                "vector_bytes":ranker.vector_bytes(),"rss_before_mib":before,
                "rss_mib":rss("VmRSS:"),"peak_mib":rss("VmHWM:")})
        );
    }
    Ok(())
}

fn show(a: &Args) -> Result<()> {
    for s in &Catalog::read(Path::new(&a.catalog))?.servers {
        for t in &s.tools {
            let mut row = json!({"id":t.id(),"alias":t.alias(),"hash":t.hash,"tokens":t.estimate(),
                    "effects":t.effects,"unchecked":t.unchecked});
            if a.features {
                row["function"] = t.function();
            }
            println!("{row}");
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let list: Vec<String> = std::env::args().skip(1).collect();
    let command = list.first().map(String::as_str).unwrap_or_default();
    match command {
        "rank" => rank(&args(&list[1..])?),
        "bench" => bench(&args(&list[1..])?),
        "show" => show(&args(&list[1..])?),
        _ => bail!("{USAGE}"),
    }
}
