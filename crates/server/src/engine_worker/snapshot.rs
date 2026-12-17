//! Native-only prompt cache. Restore once into an empty worker. Existing live
//! and parked sequences always use the normal in-memory prefix search.
use super::{Options, run::Shop};
use crate::worker::GenRequest;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{self, Read};
use std::path::PathBuf;
use std::time::Instant;

mod file;

pub(crate) struct Snapshot {
    path: PathBuf,
    _lease: std::fs::File,
    identity: [u8; 32],
}

// Use a fixed partition independent of CPU count. Bind every mapped byte
// (including a replacement PLE table) without relying on names or mtimes.
// This private cache key is separate from the published whole-file hashes.
fn fingerprint(bytes: &[u8], workers: usize) -> io::Result<[u8; 32]> {
    let mut hash = Sha256::new().chain_update((bytes.len() as u64).to_le_bytes());
    let parts: Vec<_> = bytes.chunks(bytes.len().div_ceil(16).max(1)).collect();
    for batch in parts.chunks(workers) {
        std::thread::scope(|scope| -> io::Result<()> {
            let mut jobs = Vec::new();
            for &part in batch {
                jobs.push(
                    std::thread::Builder::new()
                        .spawn_scoped(scope, move || Sha256::digest(part))?,
                );
            }
            for job in jobs {
                hash.update(
                    job.join()
                        .map_err(|_| io::Error::other("weight hash failed"))?,
                );
            }
            Ok(())
        })?;
    }
    Ok(hash.finalize().into())
}

#[test]
fn weight_identity_is_content_bound_and_cpu_independent() {
    let bytes: Vec<u8> = (0..=254).collect();
    let key = fingerprint(&bytes, 1).unwrap();
    assert_eq!(key, fingerprint(&bytes, 6).unwrap());
    assert_ne!(key, fingerprint(&bytes[1..], 2).unwrap());
    let mut changed = bytes;
    changed[252] ^= 1;
    assert_ne!(key, fingerprint(&changed, 16).unwrap());
}

impl Snapshot {
    pub(crate) fn new(
        dir: PathBuf,
        lease: std::fs::File,
        config: &Value,
        w: &model::Weights,
    ) -> io::Result<Self> {
        // The GGUF includes the tokenizer and template. Bind the actual code
        // too, including the shaders and the template implementation.
        let mut hash = Sha256::new().chain_update(config.to_string());
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(16));
        for file in &w.model.files {
            hash.update(fingerprint(&file.mmap, workers)?);
        }
        #[cfg(target_os = "linux")]
        let mut exe = std::fs::File::open("/proc/self/exe")?;
        #[cfg(not(target_os = "linux"))]
        let mut exe = std::fs::File::open(std::env::current_exe()?)?;
        let mut buf = vec![0; 256 << 10];
        loop {
            let n = exe.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        Ok(Self {
            path: dir.join("native.ckpt"),
            _lease: lease,
            identity: hash.finalize().into(),
        })
    }

    fn key(&self, device: &str) -> [u8; 32] {
        Sha256::new()
            .chain_update(self.identity)
            .chain_update(engine::decode::pf_max().to_le_bytes())
            .chain_update(device)
            .finalize()
            .into()
    }
}

pub(crate) fn supported(opt: &Options) -> bool {
    opt.seqs == 1 && opt.vision.is_none() && opt.depth.drafts() > 0
}

pub(super) fn restore(shop: &mut Shop<'_, '_, '_>, req: &GenRequest) -> gpu::Result<Option<Value>> {
    if !req.checkpoint || !req.cache_prompt || !req.images.is_empty() {
        return Ok(None);
    }
    let Some(cache) = &shop.opt.snapshot else {
        return Ok(Some(json!({"load":"unsupported"})));
    };
    if shop.sess.resident() > 0 || shop.sess.parked() > 0 {
        return Ok(Some(json!({"load":"in_memory"})));
    }
    let start = Instant::now();
    let mut report =
        match file::Source::open(&cache.path, &cache.key(&shop.g.name), &req.prompt, |n| {
            shop.dec.snapshot_bytes(n)
        }) {
            Err(reason) => json!({"load":reason}),
            // The disk format has no batch history. Avoid copying a payload
            // that a greedy tool request would immediately discard in resume.
            Ok(_) if req.match_prefill && !gpu::window_prefill() => {
                json!({"load":"missing_prefill_plan"})
            }
            Ok(source) => {
                let (n, bytes) = (source.n, source.bytes);
                let mut reason = "budget";
                let restored = shop.sess.import_prompt(shop.dec, &req.prompt, n, |dst| {
                    reason = "invalid_payload";
                    source.verify(dst)
                })?;
                if restored {
                    json!({"load":"hit","tokens":n,"read_bytes":bytes})
                } else {
                    json!({"load":reason})
                }
            }
        };
    report["load_ms"] = json!(start.elapsed().as_secs_f64() * 1000.);
    Ok(Some(report))
}

pub(super) fn save(
    shop: &mut Shop<'_, '_, '_>,
    req: &GenRequest,
    report: &mut Option<Value>,
) -> gpu::Result<()> {
    let (Some(cache), Some(report)) = (&shop.opt.snapshot, report) else {
        return Ok(());
    };
    let start = Instant::now();
    let n = req.prompt.len().saturating_sub(1) as u32;
    if shop
        .dec
        .snapshot_bytes(n)
        .and_then(|b| file::size(n, b))
        .is_none()
    {
        report["save"] = json!("invalid_size");
        return Ok(());
    }
    let prefix = &req.prompt[..n as usize];
    let key = cache.key(&shop.g.name);
    report["save"] = json!("unavailable");
    shop.sess.export_prompt(shop.dec, &req.prompt, |payload| {
        match file::save(&cache.path, &key, prefix, payload) {
            Ok(bytes) => {
                report["save"] = json!("saved");
                report["written_bytes"] = json!(bytes);
                true
            }
            Err(e) => {
                report["save"] = json!(if e.kind() == io::ErrorKind::StorageFull {
                    "storage_full"
                } else {
                    "write_error"
                });
                false
            }
        }
    })?;
    report["save_ms"] = json!(start.elapsed().as_secs_f64() * 1000.);
    Ok(())
}

#[cfg(test)]
mod ma12;
