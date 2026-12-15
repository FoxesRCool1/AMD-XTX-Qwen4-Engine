//! A model made of GGUF shards.

use super::*;
mod positioned;

/// A model made of one or more GGUF shards (`*-0000N-of-0000M.gguf`).
pub struct Model {
    pub files: Vec<GgufFile>,
    index: BTreeMap<String, usize>,
    tensors: Vec<TensorInfo>,
}

/// Paths of all shards, given the path of any shard. Non-split files return themselves.
pub fn shard_paths(path: &Path) -> Vec<PathBuf> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    // pattern: <prefix>-NNNNN-of-MMMMM.gguf
    if let Some(stem) = name.strip_suffix(".gguf")
        && stem.len() > 15
        && stem.is_char_boundary(stem.len() - 15)
        && let (prefix, tail) = stem.split_at(stem.len() - 15)
        && tail.is_ascii()
        && tail.as_bytes()[0] == b'-'
        && &tail[6..10] == "-of-"
        && tail[1..6].bytes().all(|c| c.is_ascii_digit())
        && let Ok(m) = tail[10..].parse::<usize>()
    {
        let dir = path.parent().unwrap_or(Path::new("."));
        return (1..=m)
            .map(|i| dir.join(format!("{prefix}-{i:05}-of-{m:05}.gguf")))
            .collect();
    }
    vec![path.to_path_buf()]
}

/// Own the warm-up reader for exactly the lifetime of a device load.
pub struct Prefetch(Arc<()>, Option<std::thread::JoinHandle<()>>);
impl Drop for Prefetch {
    fn drop(&mut self) {
        self.0 = Arc::new(());
        if let Some(worker) = self.1.take() {
            let _ = worker.join();
        }
    }
}

impl Model {
    /// Open a model from any of its shard paths.
    pub fn open(path: impl AsRef<Path>) -> Result<Model> {
        let paths = shard_paths(path.as_ref());
        if paths.is_empty() {
            return bad("invalid shard count of zero");
        }
        let files = paths
            .iter()
            .enumerate()
            .map(|(i, p)| GgufFile::open(p, i))
            .collect::<Result<Vec<_>>>()?;
        if files.len() > 1 {
            let count = files[0].kv.get("split.count").and_then(Value::as_u64);
            if count != Some(files.len() as u64) {
                return bad(format!(
                    "split.count {count:?} but {} shards found",
                    files.len()
                ));
            }
            for (i, f) in files.iter().enumerate() {
                if f.kv.get("split.no").and_then(Value::as_u64) != Some(i as u64) {
                    return bad(format!("{}: split.no is not {i}", f.path.display()));
                }
            }
        }
        let mut index = BTreeMap::new();
        let mut tensors = Vec::new();
        for f in &files {
            for t in &f.tensors {
                if index.insert(t.name.clone(), tensors.len()).is_some() {
                    return bad(format!("duplicate tensor {}", t.name));
                }
                tensors.push(t.clone());
            }
        }
        if let Some(n) = files[0]
            .kv
            .get("split.tensors.count")
            .and_then(Value::as_u64)
            && n != tensors.len() as u64
        {
            return bad(format!(
                "split.tensors.count {n} but {} tensors",
                tensors.len()
            ));
        }
        Ok(Model {
            files,
            index,
            tensors,
        })
    }

    /// Keep the exact read-only mappings for reload, but release this
    /// process's resident pages after the last user has finished.
    #[cfg(target_os = "linux")]
    pub fn discard_resident_pages(&mut self) -> std::io::Result<()> {
        for file in &mut self.files {
            let map = Arc::get_mut(&mut file.mmap).ok_or(std::io::ErrorKind::ResourceBusy)?;
            // SAFETY: mutable access to both Model and the unique mapping
            // excludes borrowed slices. No changes are made to the file.
            unsafe {
                map.unchecked_advise(memmap2::UncheckedAdvice::DontNeed)?;
            }
        }
        Ok(())
    }

    /// Replace an entire single-tensor data shard in an already opened model.
    /// Read exactly the supplied file, even if its name looks like part of another
    /// split. Its own split metadata describes its original packaging.
    pub fn replace_tensor_file(&mut self, name: &str, path: &Path) -> Result<()> {
        let Some(&index) = self.index.get(name) else {
            return bad(format!("missing tensor {name}"));
        };
        let old = &self.tensors[index];
        let shard = old.shard;
        if shard == 0 || self.files[shard].tensors.len() != 1 {
            return bad(format!("{name} must occupy a separate data shard"));
        }
        let file = GgufFile::open(path, shard)?;
        let [new] = file.tensors.as_slice() else {
            return bad(format!("expected exactly one tensor ({name})"));
        };
        if new.name != name || new.dims != old.dims {
            return bad(format!(
                "expected {name} {:?}, got {} {:?}",
                old.dims, new.name, new.dims
            ));
        }
        self.tensors[index] = new.clone();
        self.files[shard] = file;
        Ok(())
    }

    /// Metadata of the first shard (the one that carries the model metadata).
    pub fn kv(&self, key: &str) -> Option<&Value> {
        self.files[0].kv.get(key)
    }
    pub fn kv_u64(&self, key: &str) -> Result<u64> {
        self.kv(key)
            .and_then(Value::as_u64)
            .ok_or_else(|| Error::Format(format!("missing integer key {key}")))
    }
    pub fn kv_f64(&self, key: &str) -> Result<f64> {
        self.kv(key)
            .and_then(Value::as_f64)
            .ok_or_else(|| Error::Format(format!("missing float key {key}")))
    }
    pub fn kv_str(&self, key: &str) -> Result<&str> {
        self.kv(key)
            .and_then(Value::as_str)
            .ok_or_else(|| Error::Format(format!("missing string key {key}")))
    }
    pub fn tensors(&self) -> &[TensorInfo] {
        &self.tensors
    }
    pub fn tensor(&self, name: &str) -> Option<&TensorInfo> {
        self.index.get(name).map(|&i| &self.tensors[i])
    }
    /// Raw bytes of a tensor (mmapped; pages are read on first touch).
    pub fn data(&self, t: &TensorInfo) -> &[u8] {
        let f = &self.files[t.shard];
        let start = (f.data_offset + t.offset) as usize;
        &f.mmap[start..start + t.n_bytes() as usize]
    }
    /// Reads `dst.len()` bytes of a tensor from byte `off` with a plain file read (through the page
    /// cache). From a cold cache this is several times faster than touching [`Model::data`]: a page
    /// fault reads one read-ahead window (512 KB) at a time, which loaded the model at 0.54 GB/s (TODO
    /// L7) on a drive that delivers 6.7 GB/s. Calls on different `lane`s may run at the same time.
    pub fn read_at(
        &self,
        t: &TensorInfo,
        off: u64,
        dst: &mut [u8],
        lane: usize,
    ) -> std::io::Result<()> {
        assert!(
            off.checked_add(dst.len() as u64)
                .is_some_and(|end| end <= t.n_bytes()),
            "{}: read out of bounds",
            t.name
        );
        let f = &self.files[t.shard];
        positioned::read(
            &f.lanes[lane % f.lanes.len()],
            dst,
            f.data_offset + t.offset + off,
        )
    }
    /// Warm the page cache using sequential reads. On Linux, also install the
    /// page table entries for each completed range. This avoids thousands of
    /// first-touch faults when the process cannot lock the table in RAM.
    pub fn prefetch(&self, t: &TensorInfo) -> Option<Prefetch> {
        let f = &self.files[t.shard];
        // Keep reading the selected file even if its directory entry is replaced.
        let file = f.lanes[0].try_clone().ok()?;
        let owner = Arc::new(());
        let alive = Arc::downgrade(&owner);
        let mut off = f.data_offset + t.offset;
        let end = off + t.n_bytes();
        let mapping = Arc::downgrade(&f.mmap);
        let worker = std::thread::Builder::new()
            .name("ple-prefetch".into())
            .spawn(move || {
                let mut buf = vec![0u8; 4 << 20];
                #[cfg(target_os = "linux")]
                let mut populate = true;
                while off < end && alive.strong_count() > 0 {
                    // A failed load or a replaced shard must not keep warming a stale file.
                    let Some(_map) = mapping.upgrade() else {
                        return;
                    };
                    let n = buf.len().min((end - off) as usize);
                    if positioned::read(&file, &mut buf[..n], off).is_err() {
                        return;
                    }
                    // Only advise bytes we just read, never the entire file in one
                    // call. Older kernels and restricted hosts can reject the advice.
                    #[cfg(target_os = "linux")]
                    if populate {
                        populate = _map
                            .advise_range(memmap2::Advice::PopulateRead, off as usize, n)
                            .is_ok();
                    }
                    off += n as u64;
                }
            })
            .ok()?;
        Some(Prefetch(owner, Some(worker)))
    }
    /// Pins the shard that holds `t` in RAM (`mlock` of its whole mapping: what is not cached yet is
    /// read, and memory pressure cannot evict it afterwards). Meant for the n-gram table, which is its
    /// shard. Fails with the OS error when `RLIMIT_MEMLOCK` is too small.
    pub fn lock(&self, t: &TensorInfo) -> std::io::Result<()> {
        #[cfg(unix)]
        {
            self.files[t.shard].mmap.lock()
        }
        #[cfg(not(unix))]
        {
            let _ = t;
            Err(std::io::ErrorKind::Unsupported.into())
        }
    }
    /// Undoes [`Model::lock`]: the pages are ordinary page cache again.
    pub fn unlock(&self, t: &TensorInfo) -> std::io::Result<()> {
        #[cfg(unix)]
        {
            self.files[t.shard].mmap.unlock()
        }
        #[cfg(not(unix))]
        {
            let _ = t;
            Err(std::io::ErrorKind::Unsupported.into())
        }
    }
    /// Raw bytes of rows `[r0, r0 + n)` of a tensor viewed as a 2-D matrix of `row_len` columns.
    pub fn rows(&self, t: &TensorInfo, r0: u64, n: u64) -> &[u8] {
        assert!(
            r0 + n <= t.n_rows(),
            "{}: rows {r0}+{n} out of {}",
            t.name,
            t.n_rows()
        );
        let rb = t.ty.row_bytes(t.row_len()) as usize;
        let d = self.data(t);
        &d[r0 as usize * rb..(r0 + n) as usize * rb]
    }
}
