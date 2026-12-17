//! A single private file in the leased agent session. No path, GPU offset,
//! allocation size, or sampler state is taken from the file.
use sha2::{Digest, Sha256};
#[cfg(test)]
use std::fs;
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::path::Path;

const MAGIC: &[u8; 8] = b"AMDKV001";
const LIMIT: u64 = 4 << 30;
const HEADER: u64 = 8 + 32 + 4;

pub(super) fn size(n: u32, payload: u64) -> Option<u64> {
    (n <= 262144 && (1..=LIMIT).contains(&payload))
        .then(|| HEADER + 4 * u64::from(n) + payload + 32)
        .filter(|&bytes| bytes <= LIMIT)
}

fn header(key: &[u8; 32], ids: &[u32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(HEADER as usize + ids.len() * 4);
    bytes.extend(MAGIC);
    bytes.extend(key);
    bytes.extend((ids.len() as u32).to_le_bytes());
    for id in ids {
        bytes.extend(id.to_le_bytes());
    }
    bytes
}

pub(super) struct Source {
    pub n: u32,
    pub bytes: u64,
    file: File,
    hash: Sha256,
}

impl Source {
    pub(super) fn open(
        path: &Path,
        key: &[u8; 32],
        prompt: &[u32],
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
        let n = u32::from_le_bytes(fixed[40..].try_into().unwrap());
        if n as usize >= prompt.len() {
            return Err("prefix_miss");
        }
        let bytes = payload(n).and_then(|b| size(n, b)).ok_or("invalid_size")?;
        if metadata.len() != bytes {
            return Err("invalid_size");
        }
        let expected = header(key, &prompt[..n as usize]);
        let mut tokens = vec![0; n as usize * 4];
        file.read_exact(&mut tokens).map_err(|_| "truncated")?;
        if tokens != expected[HEADER as usize..] {
            return Err("prefix_miss");
        }
        // The decoder allocates the entire staging buffer before calling
        // verify. Reject corrupt data here using constant scratch space, then
        // recheck the actual staged bytes in case the file changed meanwhile.
        let offset = expected.len() as u64;
        let hash = Sha256::new().chain_update(expected);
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
            n,
            bytes,
            hash,
        })
    }

    pub(super) fn verify(mut self, dst: &mut [u8]) -> bool {
        let mut digest = [0; 32];
        self.file.read_exact(dst).is_ok()
            && self.file.read_exact(&mut digest).is_ok()
            && matches!(self.file.read(&mut [0]), Ok(0))
            && digest == <[u8; 32]>::from(self.hash.chain_update(dst).finalize())
    }
}

pub(super) fn save(path: &Path, key: &[u8; 32], ids: &[u32], payload: &[u8]) -> io::Result<u64> {
    let total = size(ids.len() as u32, payload.len() as u64).ok_or(io::ErrorKind::InvalidInput)?;
    let head = header(key, ids);
    let digest = Sha256::new()
        .chain_update(&head)
        .chain_update(payload)
        .finalize();
    artifact::publish(path, "checkpoint", total, |file| {
        file.write_all(&head)?;
        file.write_all(payload)?;
        file.write_all(&digest)
    })?;
    Ok(total)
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
        let open = |k, p: &[u32]| Source::open(&path, &k, p, |n| (n == 3).then_some(5));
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
        assert!(size(3, LIMIT).is_none());
        assert!(size(262145, 1).is_none());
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
