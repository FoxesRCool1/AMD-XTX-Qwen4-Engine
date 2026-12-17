//! A positive match requires every entry, including every enclosing directory.
//! No cached metadata or file contents. A live tree with extra or omitted
//! paths must go through the ordinary capture filters instead.
use super::*;
use std::collections::HashSet;
use std::ffi::CString;
use std::os::fd::FromRawFd;

type Directory = (File, String);

fn child(parent: &File, name: &str, directory: bool) -> Result<File> {
    let name = CString::new(name)?;
    let flags = libc::O_RDONLY
        | libc::O_NONBLOCK
        | libc::O_NOFOLLOW
        | libc::O_CLOEXEC
        | if directory { libc::O_DIRECTORY } else { 0 };
    // SAFETY: name is a single directory entry, parent remains borrowed,
    // and only the newly opened descriptor is converted to an owned File.
    let raw = unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), flags) };
    if raw < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(unsafe { File::from_raw_fd(raw) })
}

#[derive(Default)]
struct Count {
    files: usize,
    bytes: usize,
}

fn walk(tree: &Tree, pending: &mut Vec<Directory>, split: bool) -> Result<Count> {
    let mut count = Count::default();
    let mut names = HashSet::new();
    while let Some((parent, mut key)) = pending.pop() {
        let base = key.len();
        names.clear();
        for entry in fs::read_dir(fd(&parent))? {
            let entry = entry?;
            let ty = entry.file_type()?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("unknown file"))?;
            key.truncate(base);
            key.push_str(&name);
            if ty.is_dir() {
                key.push('/');
                ensure!(
                    tree.range(key.clone()..)
                        .next()
                        .is_some_and(|(p, _)| p.starts_with(&key)),
                    "unexpected directory"
                );
                ensure!(pending.len() < 1023, "too many directories");
                pending.push((child(&parent, &name, true)?, key.clone()));
            } else {
                ensure!(ty.is_file(), "unexpected link or special file");
                let expected = tree.get(&key).context("unexpected file")?;
                let data = read_file(child(&parent, &name, false)?)?;
                count.bytes += data.len();
                ensure!(
                    count.bytes <= 64 << 20 && hash(data) == *expected,
                    "changed check file"
                );
                count.files += 1;
            }
            ensure!(names.insert(name), "repeated directory entry");
        }
        if split && pending.len() >= 16 {
            break;
        }
    }
    Ok(count)
}

pub(crate) fn verify(root: &Path, tree: &Tree) -> Result<()> {
    let mut pending = vec![(dir(root)?, String::new())];
    let mut total = walk(tree, &mut pending, tree.len() >= 1024)?;
    for local in scan::subtrees(pending, |mut group| walk(tree, &mut group, false))? {
        total.files += local.files;
        total.bytes += local.bytes;
    }
    ensure!(
        total.files == tree.len() && total.bytes <= 64 << 20,
        "incomplete check tree"
    );
    Ok(())
}

#[test]
fn same_length_overwrite_links_and_hidden_entries_fail_closed() -> Result<()> {
    use std::os::unix::fs::symlink;
    let root = std::env::temp_dir().join(format!("exact-{}-{}", std::process::id(), stamp()));
    fs::create_dir_all(root.join("src"))?;
    let path = root.join("src/lib.rs");
    fs::write(&path, "a")?;
    let tree = Objects::inspect(&root)?.0;
    verify(&root, &tree)?;
    let original = path.metadata()?.modified()?;
    fs::write(&path, "b")?;
    File::options()
        .write(true)
        .open(&path)?
        .set_modified(original)?;
    assert!(verify(&root, &tree).is_err());
    fs::write(&path, "a")?;
    fs::write(root.join(".git"), "")?;
    assert!(verify(&root, &tree).is_err());
    fs::remove_file(root.join(".git"))?;
    fs::rename(root.join("src"), root.join("old"))?;
    symlink("old", root.join("src"))?;
    assert!(verify(&root, &tree).is_err());
    fs::remove_dir_all(&root)?;
    Ok(())
}
