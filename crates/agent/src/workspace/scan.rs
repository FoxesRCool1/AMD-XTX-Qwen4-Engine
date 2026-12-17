//! Live proof and initial capture share one filter. Only inspection fans
//! out. Every directory is opened without following links and stays open
//! for its own reads. No persistent trust in timestamps or notifications.
use super::*;
use std::collections::{BTreeSet, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

type Directory = (File, String);

#[derive(Default)]
struct Limits {
    bytes: AtomicUsize,
    files: AtomicUsize,
    dirs: AtomicUsize,
}

#[derive(Default)]
struct Scan {
    tree: Tree,
    omitted: BTreeSet<String>,
}

impl Scan {
    fn walk(
        &mut self,
        pending: &mut Vec<Directory>,
        listed: Option<&HashSet<Vec<u8>>>,
        record: &impl Fn(&str) -> Result<String>,
        limits: &Limits,
        split: bool,
    ) -> Result<()> {
        while let Some((parent, prefix)) = pending.pop() {
            limits.dirs.fetch_sub(1, Relaxed);
            for entry in fs::read_dir(fd(&parent))? {
                let e = entry?;
                let Ok(name) = e.file_name().into_string() else {
                    continue;
                };
                let key = format!("{prefix}{name}");
                let ty = e.file_type()?;
                if ty.is_dir() && path_ok(&format!("{key}/x.rs")) && !e.path().join(".git").exists()
                {
                    pending.push((dir(&e.path())?, format!("{key}/")));
                    ensure!(
                        limits.dirs.fetch_add(1, Relaxed) < 1023,
                        "too many directories, choose a smaller workspace"
                    );
                } else if ty.is_file()
                    && path_ok(&key)
                    && listed.is_none_or(|files| files.contains(key.as_bytes()))
                {
                    // Oversized, linked, binary or key material: leave it out.
                    let Ok(s) = read(&e.path()) else {
                        if reportable(&key) {
                            self.omitted.insert(key);
                        }
                        continue;
                    };
                    ensure!(
                        limits.bytes.fetch_add(s.len(), Relaxed) + s.len() <= 64 << 20
                            && limits.files.fetch_add(1, Relaxed) < 20000,
                        "choose a smaller workspace"
                    );
                    self.tree.insert(key, record(&s)?);
                } else if ty.is_file() && listed.is_none() && reportable(&key) {
                    self.omitted.insert(key);
                }
            }

            if split && pending.len() >= 8 {
                break;
            }
        }
        Ok(())
    }
}

impl Objects {
    /// The snapshot, and the source-like files it leaves out (see [`reportable`]).
    /// One unreadable file never refuses the whole workspace.
    pub fn capture(&self, root: &Path) -> Result<(Tree, Vec<String>)> {
        Self::scan(root, false, |text| self.put(text))
    }

    /// Check for external edits without recording new user content.
    pub fn inspect(root: &Path) -> Result<(Tree, Vec<String>)> {
        Self::scan(root, true, |text| Ok(hash(text)))
    }

    fn scan(
        root: &Path,
        inspect: bool,
        record: impl Fn(&str) -> Result<String> + Sync,
    ) -> Result<(Tree, Vec<String>)> {
        // Limit Git workspaces to the index plus nonignored untracked paths.
        // Never ask Git to run a monitor, filters, diff helpers or hooks.
        let listed = if root.join(".git").exists() {
            let out = git(root)
                .args(["ls-files", "-co", "--exclude-standard", "-z"])
                .output()?;
            ensure!(out.status.success(), "cannot enumerate project");
            Some(
                out.stdout
                    .split(|b| *b == 0)
                    .map(|p| p.to_owned())
                    .collect::<std::collections::HashSet<_>>(),
            )
        } else {
            None
        };
        let mut pending = vec![(dir(root)?, String::new())];
        let limits = Limits::default();
        limits.dirs.store(1, Relaxed);
        let mut scan = Scan::default();
        scan.walk(&mut pending, listed.as_ref(), &record, &limits, inspect)?;
        for local in subtrees(pending, |mut group| {
            let mut local = Scan::default();
            local.walk(&mut group, listed.as_ref(), &record, &limits, false)?;
            Ok(local)
        })? {
            scan.tree.extend(local.tree);
            scan.omitted.extend(local.omitted);
        }
        let Scan { tree, mut omitted } = scan;
        // Git names every project file, including those below a skipped directory.
        for path in listed.iter().flatten() {
            if let Ok(path) = std::str::from_utf8(path)
                && !path.is_empty()
                && reportable(path)
                && !tree.contains_key(path)
            {
                omitted.insert(path.to_owned());
            }
        }
        Ok((tree, omitted.into_iter().take(OMITTED).collect()))
    }
}

/// Split independent directories between at most sixteen readers. Return
/// only after all started workers have left the tree, including on error.
pub(crate) fn subtrees<T: Send, R: Send>(
    pending: Vec<T>,
    work: impl Fn(Vec<T>) -> Result<R> + Sync,
) -> Result<Vec<R>> {
    if pending.is_empty() {
        return Ok(vec![]);
    }
    let n = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(16)
        .min(pending.len());
    let mut groups: Vec<Vec<T>> = (0..n).map(|_| vec![]).collect();
    for (i, entry) in pending.into_iter().enumerate() {
        groups[i % n].push(entry);
    }
    std::thread::scope(|scope| {
        let mut workers = vec![];
        let work = &work;
        for group in groups {
            workers.push(std::thread::Builder::new().spawn_scoped(scope, move || work(group))?);
        }
        workers
            .into_iter()
            .map(|worker| {
                worker
                    .join()
                    .map_err(|_| anyhow::anyhow!("directory inspection failed"))?
            })
            .collect()
    })
}

#[test]
fn parallel_inspection_matches_capture_and_detects_external_edits() -> Result<()> {
    use std::os::unix::fs::symlink;
    let root = std::env::temp_dir().join(format!("scan-{}-{}", std::process::id(), stamp()));
    fs::create_dir(&root)?;
    for i in 0..16 {
        let path = root.join(format!("dir{i}"));
        fs::create_dir(&path)?;
        fs::write(path.join("a.rs"), format!("{i:02}"))?;
        fs::write(path.join("secret.rs"), "ignored")?;
    }
    let scan = || Objects::scan(&root, false, |text| Ok(hash(text)));
    let before = scan()?;
    assert_eq!(before.0.len(), 16);
    assert_eq!(before.1.len(), 16);
    assert_eq!(Objects::inspect(&root)?, before);
    let path = root.join("dir4/a.rs");
    let time = path.metadata()?.modified()?;
    fs::write(&path, "05")?;
    File::options()
        .write(true)
        .open(&path)?
        .set_modified(time)?;
    assert_ne!(Objects::inspect(&root)?, before);
    fs::remove_file(&path)?;
    symlink("../dir5/a.rs", &path)?;
    fs::write(root.join("dir1/new.rs"), "new")?;
    let after = Objects::inspect(&root)?;
    assert_eq!(after, scan()?);
    assert!(!after.0.contains_key("dir4/a.rs"));
    assert!(after.0.contains_key("dir1/new.rs"));
    fs::remove_dir_all(root)?;
    Ok(())
}
