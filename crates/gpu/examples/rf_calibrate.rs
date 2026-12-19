//! RF05 isolated XTX calibration. Build gpu --example rf_calibrate in release.
//! --list enumerates groups without opening Vulkan. Run one fresh process per
//! group on a checked idle card. Example: rf_calibrate fp16_matrix.
//! Each raw sample covers a fixed number of fenced command-buffer submissions.
//! Counters describe logical requests. All GPU results are checked on the CPU.

use gpu::{Args, Buffer, Commands, Gpu, Heap, Result, kernels};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[path = "rf/compute.rs"]
mod compute;
#[path = "rf/memory.rs"]
mod memory;
#[path = "rf/transfer.rs"]
mod transfer;

const SAMPLES: usize = 9;
const WARM_S: f64 = 1.0;
const TARGET_S: f64 = 0.025;

#[derive(Clone, Copy, Default)]
struct Work {
    shader: &'static str,
    spec: u32,
    groups: u32,
    local: u32,
    iters: u32,
    flops: u64,
    read: u64,
    write: u64,
    sink: u64,
    footprint: u64,
    stride: u32,
}

fn unix_ns() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

fn run(g: &Gpu, cmd: &Commands, marker: &str) -> Result<f64> {
    let timing = g.run(cmd)?;
    if marker == "none" {
        assert!(timing.is_none());
        return Ok(0.0);
    }
    let timing = timing.unwrap();
    let stamps = if marker == "each" {
        cmd.dispatches()
    } else {
        1
    };
    assert_eq!(timing.each.len(), stamps);
    let ns = timing.total_us * 1e3;
    assert!(
        ns.is_finite() && ns > 0.0 && ns < 500_000_000.0,
        "invalid GPU span {ns}"
    );
    Ok(ns)
}

fn measure(
    g: &Gpu,
    key: &str,
    marker: &str,
    work: Work,
    commands: &[Commands],
    verify: impl Fn() -> Result<u64>,
) -> Result<()> {
    let phases = commands.len();
    assert!((1..=2).contains(&phases));
    let first = &commands[0];
    println!(
        "case key={key} shader={} spec={} groups={} local={} iters={} flops={} read={} write={} \
         sink={} footprint={} stride={} phases={phases} marker={marker} dispatches={} barriers={}",
        work.shader,
        work.spec,
        work.groups,
        work.local,
        work.iters,
        work.flops,
        work.read,
        work.write,
        work.sink,
        work.footprint,
        work.stride,
        first.dispatches(),
        first.barriers()
    );
    for cmd in commands {
        run(g, cmd, marker)?;
    }
    // Completion checks and readbacks are entirely outside the measured interval.
    g.once(|r| r.barrier())?;
    let expected = verify()?;
    let warm = Instant::now();
    let mut runs = 0;
    while warm.elapsed().as_secs_f64() < WARM_S {
        for cmd in commands {
            run(g, cmd, marker)?;
            runs += 1;
        }
    }
    let elapsed = warm.elapsed().as_secs_f64();
    let batches = (TARGET_S * runs as f64 / (elapsed * phases as f64)).ceil() as usize;
    let repeats = batches.clamp(1, 2048) * phases;
    println!("warm warm_s={elapsed:.6} runs={runs} checksum={expected:016x}");
    for sample in 0..SAMPLES {
        let unix = unix_ns();
        let start = Instant::now();
        let before = g.clock();
        let mut gpu_ns = 0.0;
        for i in 0..repeats {
            gpu_ns += run(g, &commands[i % phases], marker)?;
        }
        let clock = g.clock() - before;
        let wall = start.elapsed().as_nanos();
        assert_eq!(clock.runs, repeats as u64);
        println!(
            "sample index={sample} unix_ns={unix} runs={repeats} gpu_ns={gpu_ns:.3} \
             wall_ns={wall} submit_ns={:.0} wait_ns={:.0} stamp_read_ns={:.0}",
            clock.submit_s * 1e9,
            clock.wait_s * 1e9,
            clock.stamps_s * 1e9
        );
    }
    g.once(|r| r.barrier())?;
    let got = verify()?;
    assert_eq!(got, expected, "changed result after replay");
    println!("pass key={key} samples={SAMPLES} checksum={got:016x}");
    Ok(())
}

// Check every output word. The rolling checksum is just an identifier in logs.
fn check(g: &Gpu, out: &Buffer, mut reference: impl FnMut(usize) -> u32) -> Result<u64> {
    assert!(out.size.is_multiple_of(4));
    let mut bytes = vec![0; out.size as usize];
    g.download(out, 0, &mut bytes)?;
    let mut hash = 0xcbf29ce484222325u64;
    for (i, b) in bytes.chunks_exact(4).enumerate() {
        let word = u32::from_le_bytes(b.try_into().unwrap());
        assert_eq!(word, reference(i), "output word {i}");
        hash = (hash ^ u64::from(word)).wrapping_mul(0x100000001b3);
    }
    Ok(hash)
}

fn cases() -> Vec<String> {
    let mut out: Vec<_> = [
        "fp16_matrix",
        "fp32_independent",
        "fp32_dependent",
        "vram_read",
        "vram_write",
        "vram_copy",
        "vram_triad",
        "device_contiguous",
        "device_scattered",
        "host_contiguous",
        "host_scattered",
        "dma_h2d",
    ]
    .map(String::from)
    .into();
    for shift in (14..=28).step_by(2) {
        for stride in [1, 17] {
            out.push(format!("cache_{}_s{stride}", 1u32 << shift));
        }
    }
    for width in [1, 128] {
        for kind in ["independent", "barrier", "chain"] {
            for mode in ["none", "span", "each"] {
                out.push(format!("dispatch_{width}_{kind}_{mode}"));
            }
        }
    }
    out
}

fn main() -> Result<()> {
    let key = std::env::args()
        .nth(1)
        .expect("one calibration case, or --list");
    let kv = [
        "kv_h2d_2048",
        "kv_h2d_483328",
        "kv_h2d_493568",
        "kv_d2h_8192",
        "kv_d2h_287",
    ];
    if key == "--list-kv" {
        for name in kv {
            println!("{name}");
        }
        return Ok(());
    }
    let list = cases();
    if key == "--list" {
        for name in list {
            println!("{name}");
        }
        return Ok(());
    }
    assert!(
        list.contains(&key) || kv.contains(&key.as_str()),
        "unknown case"
    );
    if cfg!(debug_assertions) {
        return Err(gpu::Error::Missing("use a release build".into()));
    }
    assert!(std::env::var_os("RADV_FORCE_FAMILY").is_none());
    let g = Gpu::new()?;
    assert!(g.name.contains("RX 7900 XTX") && !g.integrated);
    assert!((1..=64).contains(&g.ts_valid_bits) && g.ts_period_ns > 0.0);
    assert_ne!(g.heap_index(Heap::Device)?, g.heap_index(Heap::Host)?);
    println!(
        "device queue={} period_ns={} valid_bits={} driver={} device_heap={} host_heap={}",
        g.queue_family,
        g.ts_period_ns,
        g.ts_valid_bits,
        g.driver_version,
        g.heap_index(Heap::Device)?,
        g.heap_index(Heap::Host)?
    );
    g.check_budget(Heap::Device, 2 << 30, 1 << 30)?;
    g.check_budget(Heap::Host, 1 << 30, 4 << 30)?;
    match key.split('_').next().unwrap() {
        "fp16" | "fp32" => compute::arithmetic(&g, &key)?,
        "vram" | "cache" => memory::stream(&g, &key)?,
        "dispatch" => compute::dispatch(&g, &key)?,
        "kv" => transfer::sweep(&g, &key)?,
        _ => transfer::benchmark(&g, &key)?,
    }
    for heap in [Heap::Device, Heap::Bar, Heap::Host] {
        let h = g.held(heap);
        assert_eq!(h.buffers, 0);
        println!("heap name={heap:?} peak={}", h.peak);
    }
    Ok(())
}

#[test]
fn unique_case_names() {
    let mut c = cases();
    let n = c.len();
    c.sort();
    c.dedup();
    assert_eq!(n, c.len());
    assert_eq!(n, 46);
}
