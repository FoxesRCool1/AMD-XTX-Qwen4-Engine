//! One private, read-only check tree per writer. Never link the object
//! store into a test process or reuse a directory from a previous writer.
use super::*;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};

pub(super) struct Staged {
    pub(super) path: PathBuf,
    snapshot: String,
    owner: fs::File,
    populated: bool,
}

impl Drop for Staged {
    fn drop(&mut self) {
        if self.owned() {
            if self.populated {
                let _ = fs::remove_dir_all(&self.path);
            } else {
                let _ = fs::remove_dir(&self.path);
            }
        }
    }
}

// Disjoint destination paths. Join every worker before binding or
// dropping the tree. Small checks stay on the calling thread.
fn files(tree: &Tree, work: impl Fn(&str, &str) -> Result<()> + Sync) -> Result<()> {
    let n = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(16);
    if n == 1 || tree.len() < 1024 {
        return tree.iter().try_for_each(|(p, id)| work(p, id));
    }
    let entries: Vec<_> = tree.iter().collect();
    std::thread::scope(|scope| {
        let mut workers = vec![];
        for chunk in entries.chunks(entries.len().div_ceil(n)) {
            let work = &work;
            workers.push(std::thread::Builder::new().spawn_scoped(scope, move || {
                chunk.iter().try_for_each(|(p, id)| work(p, id))
            })?);
        }
        for worker in workers {
            worker
                .join()
                .map_err(|_| anyhow::anyhow!("check staging worker failed"))??;
        }
        Ok(())
    })
}

impl Staged {
    pub(super) fn new(obj: &Objects, snapshot: String) -> Result<Self> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nonce = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = obj
            .0
            .join(format!("check-{}-{}-{nonce}", std::process::id(), stamp()));
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        let owner = fs::File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
            .open(&path)?;
        Ok(Self {
            path,
            snapshot,
            owner,
            populated: false,
        })
    }

    // Keep an open handle so an unlinked directory's inode cannot be
    // recycled while a model request is in flight.
    pub(super) fn identity(&self) -> Result<(u64, u64)> {
        let own = self.owner.metadata()?;
        Ok((own.dev(), own.ino()))
    }

    fn owned(&self) -> bool {
        matches!((self.path.symlink_metadata(), self.identity()),
            (Ok(now), Ok(id)) if now.is_dir() && (now.dev(), now.ino()) == id)
    }

    fn fill(&mut self, obj: &Objects, tree: &Tree) -> Result<()> {
        use std::os::fd::AsRawFd;
        let root = PathBuf::from(format!("/proc/self/fd/{}", self.owner.as_raw_fd()));
        ensure!(
            self.owned() && fs::read_dir(&root)?.next().is_none(),
            "changed check directory"
        );
        self.populated = true;
        files(tree, |p, id| {
            ensure!(workspace::path_ok(p), "unsafe snapshot");
            let dest = root.join(p);
            fs::create_dir_all(dest.parent().unwrap())?;
            fs::File::create_new(dest)?.write_all(&obj.get(id)?)?;
            Ok(())
        })?;
        ensure!(self.owned(), "replaced check directory");
        Ok(())
    }

    fn verify(&self, tree: &Tree) -> Result<()> {
        ensure!(self.owned(), "replaced check directory");
        workspace::exact::verify(&self.path, tree)
    }
}

#[derive(Default)]
pub(crate) struct Staging {
    current: Option<Staged>,
    pub copy: Duration,
}

impl Staging {
    // A staged snapshot was created only after checking path_ok on every
    // file. The same paths must exist now, with no extras (including .git).
    pub(crate) fn exact_live(&self, root: &Path, tree: &Tree) -> bool {
        tree.len() >= 1024
            && tree.len() <= 20000
            && self
                .current
                .as_ref()
                .is_some_and(|c| c.snapshot == fingerprint(tree))
            && !root.join(".git").exists()
            && workspace::exact::verify(root, tree).is_ok()
    }

    pub(super) fn matching(&self, tree: &Tree) -> Option<&Staged> {
        self.current
            .as_ref()
            .filter(|s| s.snapshot == fingerprint(tree) && s.owned())
    }
    pub(super) fn prepare(
        &mut self,
        obj: &Objects,
        tree: &Tree,
        empty: Option<Staged>,
    ) -> Result<PathBuf> {
        let start = Instant::now();
        let result = self.stage(obj, tree, empty);
        self.copy += start.elapsed();
        result
    }

    fn stage(&mut self, obj: &Objects, tree: &Tree, empty: Option<Staged>) -> Result<PathBuf> {
        let snapshot = fingerprint(tree);
        if let Some(old) = &self.current
            && old.snapshot == snapshot
            && old.verify(tree).is_ok()
        {
            return Ok(old.path.clone());
        }
        self.current = None;
        let mut staged = match empty {
            Some(dir) if dir.snapshot == snapshot => dir,
            _ => Staged::new(obj, snapshot)?,
        };
        staged.fill(obj, tree)?;
        let path = staged.path.clone();
        self.current = Some(staged);
        Ok(path)
    }
}

#[test]
fn private_tree_rejects_changes_and_never_links_sources() -> Result<()> {
    use std::os::unix::fs::{MetadataExt, symlink};
    let root = std::env::temp_dir().join(format!("staging-{}-{}", std::process::id(), stamp()));
    fs::create_dir(&root)?;
    let obj = Objects(root.clone());
    let mut stage = Staging::default();
    let mut tree = Tree::from([("src/a.py".to_owned(), obj.put("one")?)]);
    let dir = stage.prepare(&obj, &tree, None)?;
    let file = dir.join("src/a.py");
    assert_eq!(file.metadata()?.nlink(), 1);
    let held = fs::File::open(&file)?;
    let same = stage.prepare(&obj, &tree, None)?;
    assert_eq!(
        held.metadata()?.ino(),
        same.join("src/a.py").metadata()?.ino()
    );
    fs::write(file, "bad")?;
    let dir = stage.prepare(&obj, &tree, None)?;
    assert_eq!(fs::read_to_string(dir.join("src/a.py"))?, "one");
    symlink(&root, dir.join(".link"))?;
    let dir = stage.prepare(&obj, &tree, None)?;
    assert!(dir.join(".link").symlink_metadata().is_err());
    tree.insert("src/a.py".into(), obj.put("two")?);
    let dir = stage.prepare(&obj, &tree, None)?;
    assert_eq!(fs::read_to_string(dir.join("src/a.py"))?, "two");
    drop(stage);
    assert!(!dir.exists());
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn parallel_verification_rejects_unexpected_entries_and_missing_files() -> Result<()> {
    let path = std::env::temp_dir().join(format!("verify-{}-{}", std::process::id(), stamp()));
    fs::create_dir(&path)?;
    let owner = fs::File::open(&path)?;
    let staged = Staged {
        path: path.clone(),
        snapshot: String::new(),
        owner,
        populated: true,
    };
    let mut tree = Tree::new();
    for dir in 0..16 {
        fs::create_dir(path.join(dir.to_string()))?;
        for i in 0..64 {
            let name = format!("{dir}/{i}.rs");
            fs::write(path.join(&name), "ok")?;
            tree.insert(name, hash("ok"));
        }
    }
    staged.verify(&tree)?;
    fs::create_dir(path.join("13/extra"))?;
    assert!(staged.verify(&tree).is_err());
    fs::remove_dir(path.join("13/extra"))?;
    fs::remove_file(path.join("7/0.rs"))?;
    assert!(staged.verify(&tree).is_err());
    fs::write(path.join("11/.hidden"), "ok")?;
    assert!(staged.verify(&tree).is_err());
    fs::remove_file(path.join("11/.hidden"))?;
    fs::write(path.join("7/0.rs"), "no")?;
    assert!(staged.verify(&tree).is_err());
    Ok(())
}

#[test]
fn replacing_a_reserved_directory_cannot_redirect_the_writer() -> Result<()> {
    use std::os::unix::fs::symlink;
    let root = std::env::temp_dir().join(format!("reserve-{}-{}", std::process::id(), stamp()));
    fs::create_dir(&root)?;
    let obj = Objects(root.clone());
    let tree = Tree::from([("test.py".to_owned(), obj.put("pass")?)]);
    for link in [true, false] {
        let mut staged = Staged::new(&obj, fingerprint(&tree))?;
        let path = staged.path.clone();
        fs::remove_dir(&path)?;
        if link {
            symlink(&root, &path)?;
        } else {
            fs::create_dir(&path)?;
        }
        assert!(staged.fill(&obj, &tree).is_err());
        drop(staged);
        assert!(path.exists() && !path.join("test.py").exists());
    }
    fs::remove_dir_all(root)?;
    Ok(())
}
