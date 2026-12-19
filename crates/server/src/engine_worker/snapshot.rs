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
    head: std::sync::Mutex<Option<Head>>,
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
            head: Default::default(),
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

// Slots are individually atomic. Replacing the base breaks every old link.
// A slot is only reused after its replacement parent has been published.
const MAX_DELTAS: u32 = 4;
struct Head {
    depth: u32,
    digest: [u8; 32],
    ids: Vec<u32>,
    ends: Vec<u32>,
}

impl Head {
    fn n(&self) -> u32 {
        self.ids.len() as u32
    }
    fn child_key(&self, key: [u8; 32]) -> [u8; 32] {
        // The parent digest covers its own key, recursively including the
        // base, every preceding ID, plan and the complete state at each cut.
        Sha256::new()
            .chain_update(b"AMDKV002-delta")
            .chain_update(key)
            .chain_update(self.digest)
            .chain_update(self.n().to_le_bytes())
            .chain_update((self.depth + 1).to_le_bytes())
            .finalize()
            .into()
    }
}

impl Snapshot {
    fn target(&self, device: &str, parent: Option<&Head>) -> (PathBuf, [u8; 32]) {
        let key = self.key(device);
        match parent {
            None => (self.path.clone(), key),
            Some(h) => (
                self.path
                    .with_file_name(format!("native.ckpt.{}", h.depth + 1)),
                h.child_key(key),
            ),
        }
    }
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
    let mut head = cache.head.lock().unwrap();
    *head = None;
    let ctx = shop.dec.ctx;
    let headers = shop
        .opt
        .turn_start
        .map(|t| super::marks::header_marks(&req.prompt, t, shop.opt.system_role))
        .unwrap_or_default();
    let mut bytes = 0;
    let mut layers = Vec::new();
    let reason = loop {
        let t = Instant::now();
        let from = head.as_ref().map_or(0, Head::n);
        let (path, key) = cache.target(&shop.g.name, head.as_ref());
        let source =
            match file::Source::open(&path, &key, &req.prompt[from as usize..], ctx - from, |m| {
                shop.dec.snapshot_range_bytes(from..from.checked_add(m)?)
            }) {
                Ok(s) => s,
                Err(e) => break e,
            };
        let verify_ms = t.elapsed().as_secs_f64() * 1000.;
        let n = from + source.n;
        let mut ends = head.as_ref().map_or_else(Vec::new, |h| h.ends.clone());
        ends.extend(source.ends.iter().map(|end| from + end));
        if (from != 0 || (req.match_prefill && !gpu::window_prefill()))
            && !engine::spec::Session::accepts_snapshot_plan(
                ctx,
                req.prompt.len(),
                &headers,
                n,
                &ends,
            )
        {
            break "incompatible_prefill_plan";
        }
        let digest = source.digest;
        let size = source.bytes;
        let mut reason = "budget";
        if !shop
            .sess
            .import_prompt(shop.dec, &req.prompt, from..n, &ends, |dst| {
                reason = "invalid_payload";
                source.verify_parts(dst)
            })?
        {
            break reason;
        }
        let depth = layers.len() as u32;
        bytes += size;
        layers.push(json!({"generation":depth,"tokens":n,"bytes":size,"verify_ms":verify_ms,"ms":t.elapsed().as_secs_f64()*1000.}));
        *head = Some(Head {
            depth,
            digest,
            ends,
            ids: req.prompt[..n as usize].to_vec(),
        });
        if depth == MAX_DELTAS {
            break "limit";
        }
    };
    let mut report = match head.as_ref() {
        Some(h) => {
            json!({"load":"hit","tokens":h.n(),"generation":h.depth,"read_bytes":bytes,"layers":layers,"chain_stop":reason})
        }
        None => json!({"load":reason}),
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
    let mut head = cache.head.lock().unwrap();
    let prior = head.as_ref().filter(|h| req.prompt.starts_with(&h.ids));
    let committed = prior.map_or(0, Head::n);
    let pending = req.prompt.len().saturating_sub(committed as usize);
    report["pending_tokens"] = json!(pending);
    report["durable_tokens"] = json!(committed);
    if req.checkpoint_read_only {
        report["save"] = json!("read_only");
        return Ok(());
    }
    let strict = req.match_prefill && !gpu::window_prefill();
    let incremental = req.checkpoint_interval > 0 && strict;
    if incremental && prior.is_some() && pending < req.checkpoint_interval as usize {
        report["save"] = json!("deferred");
        return Ok(());
    }
    let ctx = shop.dec.ctx;
    let Some((n, ends)) = shop.sess.snapshot_boundary(shop.dec, strict) else {
        report["save"] = json!("no_boundary");
        return Ok(());
    };
    if incremental && n <= committed {
        report["save"] = json!("no_new_batch");
        return Ok(());
    }
    let parent = prior.filter(|h| {
        incremental && h.depth < MAX_DELTAS && !h.ends.is_empty() && ends.starts_with(&h.ends)
    });
    let (path, key) = cache.target(&shop.g.name, parent);
    let from = parent.map_or(0, Head::n);
    let generation = parent.map_or(0, |h| h.depth + 1);
    let cuts = ends[parent.map_or(0, |h| h.ends.len())..]
        .iter()
        .map(|end| end - from)
        .collect::<Vec<_>>();
    if n as usize >= req.prompt.len() {
        report["save"] = json!("invalid_size");
        return Ok(());
    }
    let prefix = &req.prompt[..n as usize];
    let staging = shop.dec.snapshot_staging_bytes(from..n);
    let payload = shop.dec.snapshot_range_bytes(from..n);
    report["payload"] = json!(payload);
    report["staging"] = json!(staging);
    let Some(total) = payload.and_then(|b| file::size(ctx - from, n - from, cuts.len() as u32, b))
    else {
        report["save"] = json!("invalid_size");
        return Ok(());
    };
    report["expected_bytes"] = json!(total);
    report["save"] = json!("unavailable");
    shop.sess
        .export_prompt(shop.dec, &req.prompt, from..n, |parts, mirrored| {
            report["mirror_bytes"] = json!(mirrored);
            report["export_ms"] = json!(start.elapsed().as_secs_f64() * 1000.);
            match file::publish(
                &path,
                &key,
                ctx - from,
                &prefix[from as usize..],
                &cuts,
                parts,
            ) {
                Ok((bytes, digest)) => {
                    *head = Some(Head {
                        depth: generation,
                        digest,
                        ids: prefix.to_vec(),
                        ends,
                    });
                    report["save"] = json!(if generation == 0 { "saved" } else { "delta" });
                    report["saved_generation"] = json!(generation);
                    report["saved_prefix"] = json!(n);
                    report["durable_tokens"] = json!(n);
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
