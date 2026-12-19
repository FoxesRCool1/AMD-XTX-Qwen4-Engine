//! A single private file in the leased agent session. No path, GPU offset,
//! allocation size, or sampler state is taken from the file.
use sha2::{Digest, Sha256};
#[cfg(test)]
use std::fs;
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::path::Path;

const MAGIC: &[u8; 8] = b"AMDKV002";
// 1M Q8 text, eleven logical K/V pairs plus pooled keys and recurrent state.
const LIMIT: u64 = 16 << 30;
const HEADER: u64 = 8 + 32 + 4 + 4;

pub(super) fn size(ctx: u32, n: u32, count: u32, payload: u64) -> Option<u64> {
    if n == 0 || n >= ctx || count > n || payload == 0 {
        return None;
    }
    let head = HEADER + 4 * (u64::from(n) + u64::from(count));
    (head + 32)
        .checked_add(payload)
        .filter(|&bytes| bytes <= LIMIT)
}

fn valid(n: u32, ends: &[u32]) -> bool {
    ends.is_empty()
        || (ends[0] > 0 && ends.last() == Some(&n) && ends.windows(2).all(|p| p[0] < p[1]))
}

fn header(key: &[u8; 32], ids: &[u32], ends: &[u32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(HEADER as usize + (ids.len() + ends.len()) * 4);
    bytes.extend(MAGIC);
    bytes.extend(key);
    bytes.extend((ids.len() as u32).to_le_bytes());
    bytes.extend((ends.len() as u32).to_le_bytes());
    for id in ids.iter().chain(ends) {
        bytes.extend(id.to_le_bytes());
    }
    bytes
}

pub(super) struct Source {
    pub n: u32,
    pub ends: Vec<u32>,
    pub bytes: u64,
    pub digest: [u8; 32],
    file: File,
    hash: Sha256,
}

impl Source {
    pub(super) fn open(
        path: &Path,
        key: &[u8; 32],
        prompt: &[u32],
        ctx: u32,
        payload: impl FnOnce(u32) -> Option<u64>,
    ) -> Result<Self, &'static str> {
        let metadata = path.symlink_metadata().map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => "missing",
            _ => "read_error",
        })?;
        if !metadata.is_file() || metadata.len() > LIMIT {
            return Err("invalid_file");
        }
        let mut file = File::open(path).map_err(|_| "read_error")?;
        let mut fixed = [0; HEADER as usize];
        file.read_exact(&mut fixed).map_err(|_| "truncated")?;
        if &fixed[..8] != MAGIC || fixed[8..40] != *key {
            return Err("incompatible");
        }
        let n = u32::from_le_bytes(fixed[40..44].try_into().unwrap());
        if n as usize >= prompt.len() {
            return Err("prefix_miss");
        }
        let count = u32::from_le_bytes(fixed[44..].try_into().unwrap());
        let bytes = payload(n)
            .and_then(|b| size(ctx, n, count, b))
            .ok_or("invalid_size")?;
        if metadata.len() != bytes {
            return Err("invalid_size");
        }
        let mut data = vec![0; (n as usize + count as usize) * 4];
        file.read_exact(&mut data).map_err(|_| "truncated")?;
        let mut words = data
            .chunks_exact(4)
            .map(|p| u32::from_le_bytes(p.try_into().unwrap()));
        if !words
            .by_ref()
            .take(n as usize)
            .eq(prompt[..n as usize].iter().copied())
        {
            return Err("prefix_miss");
        }
        let ends: Vec<_> = words.collect();
        if !valid(n, &ends) {
            return Err("invalid_prefill_plan");
        }
        // Verify before reserving staging and again on the bytes actually imported.
        let offset = HEADER + data.len() as u64;
        let hash = Sha256::new().chain_update(fixed).chain_update(data);
        let mut check = hash.clone();
        let mut remaining = bytes - offset - 32;
        let mut chunk = [0; 65536];
        while remaining != 0 {
            let count = remaining.min(chunk.len() as u64) as usize;
            file.read_exact(&mut chunk[..count])
                .map_err(|_| "truncated")?;
            check.update(&chunk[..count]);
            remaining -= count as u64;
        }
        let mut digest = [0; 32];
        file.read_exact(&mut digest).map_err(|_| "truncated")?;
        if digest != <[u8; 32]>::from(check.finalize()) {
            return Err("invalid_payload");
        }
        file.seek(io::SeekFrom::Start(offset))
            .map_err(|_| "read_error")?;
        Ok(Self {
            file,
            ends,
            n,
            bytes,
            hash,
            digest,
        })
    }

    pub(super) fn verify_parts(mut self, dst: &mut [&mut [u8]]) -> bool {
        for part in dst {
            if self.file.read_exact(part).is_err() {
                return false;
            }
            self.hash.update(part);
        }
        let mut digest = [0; 32];
        self.file.read_exact(&mut digest).is_ok()
            && matches!(self.file.read(&mut [0]), Ok(0))
            && digest == self.digest
            && digest == <[u8; 32]>::from(self.hash.finalize())
    }

    #[cfg(test)]
    pub(super) fn verify(self, dst: &mut [u8]) -> bool {
        self.verify_parts(&mut [dst])
    }
}

pub(super) fn publish(
    path: &Path,
    key: &[u8; 32],
    ctx: u32,
    ids: &[u32],
    ends: &[u32],
    parts: &[&[u8]],
) -> io::Result<(u64, [u8; 32])> {
    let invalid = io::ErrorKind::InvalidInput;
    let n = u32::try_from(ids.len()).map_err(|_| invalid)?;
    let count = u32::try_from(ends.len()).map_err(|_| invalid)?;
    let payload = parts
        .iter()
        .try_fold(0u64, |sum, p| sum.checked_add(p.len() as u64))
        .ok_or(invalid)?;
    let total = size(ctx, n, count, payload)
        .filter(|_| valid(n, ends))
        .ok_or(invalid)?;
    let head = header(key, ids, ends);
    let mut digest = [0; 32];
    artifact::publish(path, "checkpoint", total, |file| {
        file.write_all(&head)?;
        let mut hash = Sha256::new().chain_update(&head);
        for part in parts {
            hash.update(part);
            file.write_all(part)?;
        }
        digest = hash.finalize().into();
        file.write_all(&digest)
    })?;
    Ok((total, digest))
}

#[cfg(test)]
pub(super) fn save(path: &Path, key: &[u8; 32], ids: &[u32], payload: &[u8]) -> io::Result<u64> {
    publish(path, key, 131072, ids, &[], &[payload]).map(|x| x.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_prefix_and_complete_payload_or_miss() {
        let dir = std::env::temp_dir().join(format!("h09-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("native.ckpt");
        let ids = [8, 2, 4, 9];
        let key = [42; 32];
        let open = |k, p: &[u32]| Source::open(&path, &k, p, 131072, |n| (n == 3).then_some(5));
        assert!(matches!(open(key, &ids), Err("missing")));
        let save_one = || save(&path, &key, &ids[..3], b"state").unwrap();
        save_one();
        let original = fs::read(&path).unwrap();
        assert!(matches!(open([43; 32], &ids), Err("incompatible")));
        assert!(matches!(open(key, &ids[..3]), Err("prefix_miss")));
        assert!(matches!(open(key, &[8, 6, 4, 9]), Err("prefix_miss")));
        let mut out = [0; 5];
        assert!(open(key, &[8, 2, 4, 0, 7]).unwrap().verify(&mut out));
        assert_eq!(&out, b"state");
        for i in [0, 8, 40, 44, 56, original.len() - 1] {
            let mut corrupted = original.clone();
            corrupted[i] ^= 1;
            fs::write(&path, corrupted).unwrap();
            assert!(!open(key, &ids).is_ok_and(|s| s.verify(&mut out)));
        }
        for n in [0, 12, original.len() - 1, original.len() + 1] {
            let mut bad = original.clone();
            bad.resize(n, 0);
            fs::write(&path, bad).unwrap();
            assert!(open(key, &ids).is_err());
        }
        assert!(size(131072, 3, 0, LIMIT).is_none());
        assert!(size(262144, 262145, 0, 1).is_none());
        let tmp = path.with_extension("ckpt.tmp");
        fs::write(&tmp, b"interrupted").unwrap();
        save_one();
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(fs::read(&tmp).unwrap(), b"interrupted");
        fs::remove_file(&tmp).unwrap();
        fs::create_dir(&tmp).unwrap();
        // A directory occupying the legacy temp name is harmless. Block
        // replacement of an unrelated destination even if its name matches.
        let other = dir.join("other.ckpt");
        fs::write(&other, b"user").unwrap();
        assert!(save(&other, &key, &ids[..3], b"other").is_err());
        assert_eq!(fs::read(&other).unwrap(), b"user");
        assert!(open(key, &ids).unwrap().verify(&mut out));
        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
            fs::remove_file(&path).unwrap();
            symlink(&tmp, &path).unwrap();
            assert!(matches!(open(key, &ids), Err("invalid_file")));
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn independent_file_and_context_bounds() {
    // Includes both fixed fields, IDs, plan and digest.
    let overhead = HEADER + 4 * (10 + 2) + 32;
    let old = 4_u64 << 30;
    for total in [old - 1, old, old + 1, LIMIT - 1, LIMIT, LIMIT + 1] {
        assert_eq!(
            size(32, 10, 2, total - overhead),
            (total <= LIMIT).then_some(total)
        );
    }
    assert_eq!(size(32, 10, 2, u64::MAX), None);
    let dir = std::env::temp_dir().join(format!("long-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("native.ckpt");
    let key = [3; 32];
    let ctx = 524288;
    for n in [262143, 262144, 262145, 500000, 524287, 524288, 524289] {
        let prompt = vec![42; n as usize + 1];
        let saved = publish(
            &path,
            &key,
            ctx,
            &prompt[..n as usize],
            &[2048, n],
            &[b"G", b"KV"],
        );
        assert_eq!(saved.is_ok(), n < ctx);
        if n >= ctx {
            // Give the reader an independently valid file for a larger context.
            publish(
                &path,
                &key,
                1048576,
                &prompt[..n as usize],
                &[2048, n],
                &[b"GKV"],
            )
            .unwrap();
        }
        let source = Source::open(&path, &key, &prompt, ctx, |_| Some(3));
        if n < ctx {
            let source = source.unwrap();
            assert_eq!(source.ends, [2048, n]);
            let (mut state, mut planes) = ([0], [0; 2]);
            assert!(source.verify_parts(&mut [&mut state, &mut planes]));
            assert_eq!((&state, &planes), (b"G", b"KV"));
        } else {
            assert!(matches!(source, Err("invalid_size")));
        }
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn invalid_partition_and_failed_replacement_preserve_the_base() {
    let dir = std::env::temp_dir().join(format!("replace-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("native.ckpt");
    let ids = [1, 2, 3, 4, 5, 6];
    let key = [9; 32];
    let put = |ends: &[u32]| publish(&path, &key, 32, &ids[..5], ends, &[b"good"]);
    put(&[2, 5]).unwrap();
    let old = fs::read(&path).unwrap();
    for ends in [[0, 2, 5], [2, 2, 5], [3, 2, 5], [1, 2, 4], [1, 2, 6]] {
        assert!(put(&ends).is_err());
    }
    assert!(
        artifact::publish(&path, "checkpoint", 4, |f| {
            f.write_all(b"bad")?;
            Err(io::ErrorKind::StorageFull.into())
        })
        .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), old);
    let open = || Source::open(&path, &key, &ids, 32, |_| Some(4));
    assert!(open().unwrap().verify(&mut [0; 4]));
    let mut broken = old.clone();
    broken[68..72].copy_from_slice(&5_u32.to_le_bytes());
    fs::write(&path, broken).unwrap();
    assert!(matches!(open(), Err("invalid_prefill_plan")));
    let mut legacy = old;
    legacy[..8].copy_from_slice(b"AMDKV001");
    fs::write(&path, legacy).unwrap();
    assert!(matches!(open(), Err("incompatible")));
    fs::remove_dir_all(dir).unwrap();
}
