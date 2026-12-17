//! The only place that changes a file of the project. Another program can save, delete or replace that file
//! at any moment. So the new version trades places with the current one in a single step, and only then is
//! the one that came out compared with the version the session knows. Anything else goes back.
use super::*;
use std::ffi::CString;
use std::io::{Error, ErrorKind, Result as Io};

const CHANGED: &str = "version conflict, it is not the version this session started with";
const TAKEN: &str = "version conflict, a file with this name already exists";

fn call(result: libc::c_int) -> Io<()> {
    if result == 0 {
        Ok(())
    } else {
        Err(Error::last_os_error())
    }
}
fn text(name: &str) -> Io<CString> {
    CString::new(name).map_err(|_| ErrorKind::InvalidInput.into())
}
/// The file system does not know this way of doing it.
fn unsupported(e: &Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP | libc::EISDIR)
    )
}

/// The hash of a regular file that no other program is still writing to.
fn version(path: &Path) -> Result<(File, String)> {
    let gone = |e: anyhow::Error| match e.downcast_ref::<Error>() {
        Some(e) if e.kind() == ErrorKind::NotFound => {
            anyhow::anyhow!("version conflict, it was deleted")
        }
        _ => anyhow::anyhow!("version conflict, it is no longer a readable source file ({e})"),
    };
    let file = artifact::open(path).map_err(|e| gone(e.into()))?;
    // A concurrent fork can briefly retain a descriptor until exec. Never
    // proceed on a timeout or a missing lease. Hash only after a clean probe.
    let start = Instant::now();
    while artifact::try_being_written(&file).context("cannot verify writers with a file lease")? {
        ensure!(
            start.elapsed() < Duration::from_millis(20),
            "version conflict, another program has it open for writing"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok((file, hash(read(path).map_err(gone)?)))
}

/// Owner, group, access list, other attributes and mode of the file that is replaced.
fn dress(file: &File, like: &File) -> Io<()> {
    let (want, have) = (like.metadata()?, file.metadata()?);
    if (want.uid(), want.gid()) != (have.uid(), have.gid()) {
        std::os::unix::fs::fchown(file, Some(want.uid()), Some(want.gid()))?;
    }
    artifact::copy_attributes(like, file)?;
    file.set_permissions(want.permissions())
}

/// A complete, synced file. Without a name if the file system can do that, so a crash leaves nothing.
struct Draft {
    file: File,
    part: Option<String>,
}

/// One name in a directory that was opened without following links.
struct Place {
    dir: File,
    file: String,
    /// Holds a complete version for the moment of the exchange. Fixed, so that the next apply finds it.
    spare: String,
}

impl Place {
    fn open(root: &Path, path: &str) -> Result<Self> {
        let mut at = dir(root)?;
        let (parents, file) = path.rsplit_once('/').unwrap_or(("", path));
        for part in parents.split('/').filter(|p| !p.is_empty()) {
            at = dir(&fd(&at).join(part))?;
        }
        // One apply per directory. The spare name is shared by all sessions.
        let start = Instant::now();
        while let Err(e) = at.try_lock() {
            if let fs::TryLockError::Error(error) = e {
                return Err(error).context("cannot lock the project directory");
            }
            ensure!(
                start.elapsed() < Duration::from_secs(5),
                "another apply is working in this directory"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(Self {
            dir: at,
            spare: format!(".amd-agent-{}", &hash(file)[..12]),
            file: file.into(),
        })
    }
    fn path(&self, name: &str) -> PathBuf {
        fd(&self.dir).join(name)
    }
    fn rename(&self, from: &str, to: &str, flags: libc::c_uint) -> Io<()> {
        let (from, to, at) = (text(from)?, text(to)?, self.dir.as_raw_fd());
        // SAFETY: two terminated names relative to a live directory descriptor.
        call(unsafe { libc::renameat2(at, from.as_ptr(), at, to.as_ptr(), flags) })
    }

    /// What an apply left that was killed around its exchange.
    fn clear(&self, known: &[&str]) -> Result<()> {
        let left = self.path(&self.spare);
        if left.symlink_metadata().is_err() {
            return Ok(());
        }
        ensure!(
            version(&left).is_ok_and(|(_, id)| known.contains(&id.as_str())),
            "an interrupted apply left another version of it in {}. Compare both, then remove one",
            self.spare
        );
        Ok(fs::remove_file(left)?)
    }

    fn draft(&self, data: &[u8], like: Option<&File>) -> Io<Draft> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).mode(0o600);
        let nameless = options
            .clone()
            .custom_flags(libc::O_TMPFILE)
            .open(fd(&self.dir));
        let mut draft = match nameless {
            Ok(file) => Draft { file, part: None },
            Err(e) if unsupported(&e) => {
                // An existing name alone does not establish ownership.
                let part = format!("{}.part", self.spare);
                let file = options
                    .create_new(true)
                    .open(self.path(&part))
                    .map_err(|e| {
                        Error::new(e.kind(), format!("cannot create draft {part}: {e}"))
                    })?;
                Draft {
                    file,
                    part: Some(part),
                }
            }
            Err(e) => return Err(e),
        };
        let result = draft.file.write_all(data).and_then(|()| {
            match like {
                Some(old) => dress(&draft.file, old)?,
                None => {
                    use std::os::unix::fs::PermissionsExt;
                    let mode = fs::Permissions::from_mode(0o666 & !umask());
                    draft.file.set_permissions(mode)?;
                }
            }
            draft.file.sync_all()
        });
        if let (Err(_), Some(part)) = (&result, &draft.part) {
            let _ = fs::remove_file(self.path(part));
        }
        result.map(|()| draft)
    }

    /// Gives the draft a name that must not exist yet.
    fn publish(&self, draft: &Draft, name: &str) -> Io<()> {
        let Some(part) = &draft.part else {
            let from = text(&fd(&draft.file).to_string_lossy())?;
            let to = text(name)?;
            // SAFETY: two terminated names and a live directory descriptor.
            return call(unsafe {
                libc::linkat(
                    libc::AT_FDCWD,
                    from.as_ptr(),
                    self.dir.as_raw_fd(),
                    to.as_ptr(),
                    libc::AT_SYMLINK_FOLLOW,
                )
            });
        };
        let result = fs::hard_link(self.path(part), self.path(name));
        let _ = fs::remove_file(self.path(part));
        result
    }

    fn create(&self, new: &str, data: &[u8]) -> Result<()> {
        let path = self.path(&self.file);
        if path.symlink_metadata().is_ok() {
            // An apply that was killed before it could record its success.
            ensure!(version(&path).is_ok_and(|(_, id)| id == new), TAKEN);
            return Ok(());
        }
        let draft = self.draft(data, None)?;
        self.publish(&draft, &self.file)
            .map_err(|e| match e.kind() {
                ErrorKind::AlreadyExists => anyhow::anyhow!(TAKEN),
                _ => e.into(),
            })
    }

    fn replace(&self, base: &str, new: &str, data: &[u8]) -> Result<()> {
        let (old, id) = version(&self.path(&self.file))?;
        if id == new {
            return Ok(());
        }
        ensure!(id == base, CHANGED);
        let mode = old.metadata()?.mode();
        let draft = self.draft(data, Some(&old))?;
        self.publish(&draft, &self.spare)?;
        // Our own descriptor would look like another program that writes.
        drop(draft);
        let spare = self.path(&self.spare);
        if let Err(e) = self.rename(&self.spare, &self.file, libc::RENAME_EXCHANGE) {
            fs::remove_file(spare)?;
            ensure!(
                e.kind() != ErrorKind::NotFound,
                "version conflict, it was deleted"
            );
            ensure!(
                !unsupported(&e),
                "cannot replace safely without atomic exchange ({e})"
            );
            return Err(e.into());
        }
        // Now `spare` is what was there at that moment, and no other program knows this name.
        let reason = match version(&spare) {
            Ok((f, id)) if id == base && f.metadata()?.mode() == mode => {
                return Ok(fs::remove_file(spare)?);
            }
            Ok(_) => anyhow::anyhow!(CHANGED),
            Err(e) => e,
        };
        let back = match self.rename(&self.spare, &self.file, libc::RENAME_EXCHANGE) {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                self.rename(&self.spare, &self.file, libc::RENAME_NOREPLACE)
            }
            Ok(()) if version(&spare).is_ok_and(|(_, id)| id == new) => fs::remove_file(spare),
            Ok(()) => Err(ErrorKind::AlreadyExists.into()),
            Err(e) => Err(e),
        };
        ensure!(
            back.is_ok(),
            "{reason}. It was saved twice, the other version is in {}",
            self.spare
        );
        Err(reason)
    }
}

impl Objects {
    // Human-only, one path per apply. Re-open each component without following links.
    pub fn apply(&self, root: &Path, base: &Tree, t: &Tree, path: &str) -> Result<()> {
        let new = t
            .get(path)
            .filter(|id| path_ok(path) && base.get(path) != Some(*id))
            .context("no applicable change")?;
        let data = self.get(new)?;
        let old = base.get(path);
        let write = || -> Result<File> {
            let place = Place::open(root, path)?;
            place.clear(&[new, old.unwrap_or(new)])?;
            match old {
                Some(old) => place.replace(old, new, &data)?,
                None => place.create(new, &data)?,
            }
            Ok(place.dir)
        };
        let dir = write().with_context(|| format!("{path} was not changed"))?;
        dir.sync_all()
            .with_context(|| format!("{path} was written, but its directory could not be synced"))
    }
}

#[test]
fn apply_keeps_other_versions_and_finishes_interrupted_work() {
    let base = std::env::temp_dir().join(format!("agent-apply-{}", std::process::id()));
    let (root, store) = (base.join("project"), base.join("objects"));
    fs::create_dir_all(&root).unwrap();
    fs::create_dir(&store).unwrap();
    let obj = Objects(store);
    let tree = |text: &str| Tree::from([("a.py".to_owned(), obj.put(text).unwrap())]);
    let (old, new) = (tree("old"), tree("new"));
    let (file, spare) = (
        root.join("a.py"),
        format!(".amd-agent-{}", &hash("a.py")[..12]),
    );
    let spare = root.join(spare);
    let apply = || {
        obj.apply(&root, &old, &new, "a.py")
            .map_err(|e| format!("{e:#}"))
    };
    let text = |p: &Path| fs::read_to_string(p).unwrap();

    fs::write(&file, "other").unwrap();
    assert!(
        apply()
            .unwrap_err()
            .contains("a.py was not changed: version conflict")
    );
    assert_eq!(text(&file), "other");

    fs::write(&file, "old").unwrap();
    let editor = OpenOptions::new().append(true).open(&file).unwrap();
    assert!(apply().unwrap_err().contains("open for writing"));
    drop(editor);
    assert_eq!(text(&file), "old");

    // Killed before the exchange, after it, and after another program saved in between.
    for (now, left) in [("old", "new"), ("new", "old")] {
        fs::write(&file, now).unwrap();
        fs::write(&spare, left).unwrap();
        apply().unwrap();
        assert_eq!(text(&file), "new");
        assert!(!spare.exists());
    }
    fs::write(&spare, "other").unwrap();
    assert!(apply().unwrap_err().contains("another version"));
    assert_eq!((text(&file), text(&spare)), ("new".into(), "other".into()));
    fs::remove_dir_all(base).unwrap();
}
