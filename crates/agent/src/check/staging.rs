//! One private, read-only check tree per writer. Never link the object
//! store into a test process or reuse a directory from a previous writer.
use super::*;
use std::os::unix::fs::DirBuilderExt;

struct Staged {
    path: PathBuf,
    snapshot: String,
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

// Disjoint destination paths. Join every worker before binding or
// dropping the tree. Small checks stay on the calling thread.
fn files(tree: &Tree, work: impl Fn(&str, &str) -> Result<()> + Sync) -> Result<()> {
    let n = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(8);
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
    // Enumerate even ignored entries. A new hidden file, symlink or empty
    // directory can change a check without changing any listed source.
    fn verify(&self, tree: &Tree) -> Result<()> {
        ensure!(self.path.symlink_metadata()?.is_dir(), "missing check tree");
        let mut dirs = vec![String::new()];
        let mut count = 0;
        while let Some(prefix) = dirs.pop() {
            for entry in fs::read_dir(self.path.join(&prefix))? {
                let entry = entry?;
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("unknown file"))?;
                let path = format!("{prefix}{name}");
                let ty = entry.file_type()?;
                if ty.is_dir() {
                    let dir = format!("{path}/");
                    ensure!(
                        tree.range(dir.clone()..)
                            .next()
                            .is_some_and(|(p, _)| p.starts_with(&dir)),
                        "unexpected directory"
                    );
                    dirs.push(dir);
                } else {
                    ensure!(ty.is_file() && tree.contains_key(&path), "unexpected file");
                    count += 1;
                }
            }
        }
        ensure!(count == tree.len(), "incomplete check tree");
        files(tree, |p, id| {
            ensure!(
                hash(workspace::read(&self.path.join(p))?) == id,
                "changed check file"
            );
            Ok(())
        })
    }
}

#[derive(Default)]
pub(crate) struct Staging {
    current: Option<Staged>,
    pub copy: Duration,
}

impl Staging {
    pub fn prepare(&mut self, obj: &Objects, tree: &Tree) -> Result<PathBuf> {
        let start = Instant::now();
        let result = self.stage(obj, tree);
        self.copy += start.elapsed();
        result
    }

    fn stage(&mut self, obj: &Objects, tree: &Tree) -> Result<PathBuf> {
        let snapshot = fingerprint(tree);
        if let Some(old) = &self.current
            && old.snapshot == snapshot
            && old.verify(tree).is_ok()
        {
            return Ok(old.path.clone());
        }
        self.current = None;
        let path = obj
            .0
            .join(format!("check-{}-{}", std::process::id(), stamp()));
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        let staged = Staged {
            path: path.clone(),
            snapshot,
        };
        files(tree, |p, id| {
            ensure!(workspace::path_ok(p), "unsafe snapshot");
            let dest = path.join(p);
            fs::create_dir_all(dest.parent().unwrap())?;
            fs::write(dest, obj.get(id)?)?;
            Ok(())
        })?;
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
    let dir = stage.prepare(&obj, &tree)?;
    let file = dir.join("src/a.py");
    assert_eq!(file.metadata()?.nlink(), 1);
    let held = fs::File::open(&file)?;
    let same = stage.prepare(&obj, &tree)?;
    assert_eq!(
        held.metadata()?.ino(),
        same.join("src/a.py").metadata()?.ino()
    );
    fs::write(file, "bad")?;
    let dir = stage.prepare(&obj, &tree)?;
    assert_eq!(fs::read_to_string(dir.join("src/a.py"))?, "one");
    symlink(&root, dir.join(".link"))?;
    let dir = stage.prepare(&obj, &tree)?;
    assert!(dir.join(".link").symlink_metadata().is_err());
    tree.insert("src/a.py".into(), obj.put("two")?);
    let dir = stage.prepare(&obj, &tree)?;
    assert_eq!(fs::read_to_string(dir.join("src/a.py"))?, "two");
    drop(stage);
    assert!(!dir.exists());
    fs::remove_dir_all(root)?;
    Ok(())
}
