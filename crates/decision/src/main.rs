use decision::{Bundle, Encoder, Input, Worker};
use serde_json::json;
use std::{
    io::{self, BufRead},
    path::Path,
    time::{Duration, Instant},
};

fn memory(field: &str) -> Option<f64> {
    let file = std::fs::read_to_string("/proc/self/status").ok()?;
    let kib = file
        .lines()
        .find(|line| line.starts_with(field))?
        .split_whitespace()
        .nth(1)?
        .parse::<f64>()
        .ok()?;
    Some(kib / 1024.)
}

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().collect();
    let base = Path::new(args.get(2).ok_or("missing assets")?);
    let initial = memory("VmRSS:");
    let load = Instant::now();
    if let Some(dir) = args.get(3) {
        let bundle = Bundle::load(Path::new(dir), base)?;
        if let Some(n) = args.get(4) {
            let n: usize = n.parse().map_err(|_| "length")?;
            if !(1..=256).contains(&n) {
                return Err("length".into());
            }
            let input = Input {
                text: "test ".repeat(n),
                ..Default::default()
            };
            let tokens = bundle.features(&input)?.tokens;
            let worker = Worker::new(bundle)?;
            let ms = load.elapsed().as_secs_f64() * 1000.;
            let mut samples = Vec::with_capacity(1000);
            for i in 0..1100 {
                let start = Instant::now();
                let _ = worker.ask(input.clone(), Duration::from_secs(2))?;
                if i >= 100 {
                    samples.push(start.elapsed().as_secs_f64() * 1000.);
                }
            }
            samples.sort_by(f64::total_cmp);
            println!(
                "{}",
                json!({"initial_mib":initial,"peak_mib":memory("VmHWM:"),"resident_mib":memory("VmRSS:"),"startup_ms":ms,"n":n,"tokens":tokens,"p50_ms":samples[499],"p95_ms":samples[949],"p99_ms":samples[989]})
            );
            return Ok(());
        }
        for line in io::stdin().lock().lines() {
            let input: Input = serde_json::from_str(&line.map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            let pred = bundle.score(&bundle.features(&input)?)?;
            println!(
                "{}",
                serde_json::to_string(&pred).map_err(|e| e.to_string())?
            );
        }
        return Ok(());
    }
    let enc = match args.get(1).map(String::as_str) {
        Some("blink") => Encoder::blink(base)?,
        Some("ngram") => Encoder::Ngram,
        _ => return Err("expected blink or ngram".into()),
    };
    for line in io::stdin().lock().lines() {
        let input: Input =
            serde_json::from_str(&line.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let f = enc.encode(&input)?;
        println!("{}", serde_json::to_string(&f).map_err(|e| e.to_string())?);
    }
    Ok(())
}
