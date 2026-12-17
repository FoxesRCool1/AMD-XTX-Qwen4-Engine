//! Private cache publication. A filename by itself never establishes ownership.
use std::fs::{self, File};
use std::io::{self, ErrorKind};
#[cfg(target_os = "linux")]
use std::os::{
    fd::AsRawFd,
    unix::fs::{MetadataExt, OpenOptionsExt},
};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(target_os = "linux")]
const KEY: &std::ffi::CStr = c"user.amd_engine.v1";

#[cfg(target_os = "linux")]
fn tag(f: &File, kind: &str) -> io::Result<String> {
    let m = f.metadata()?;
    // SAFETY: geteuid has no preconditions.
    if !m.is_file()
        || m.nlink() != 1
        || m.uid() != unsafe { libc::geteuid() }
        || m.mode() & 0o077 != 0
    {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok(format!("{}:{}:{kind}", m.dev(), m.ino()))
}

#[cfg(target_os = "linux")]
fn mark(f: &File, kind: &str) -> io::Result<()> {
    let value = tag(f, kind)?;
    // SAFETY: the live descriptor, terminated key and byte buffer span this call.
    if unsafe {
        libc::fsetxattr(
            f.as_raw_fd(),
            KEY.as_ptr(),
            value.as_ptr().cast(),
            value.len(),
            0,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn owned(f: &File, kind: &str) -> bool {
    let Ok(expected) = tag(f, kind) else {
        return false;
    };
    let mut value = [0u8; 192];
    // SAFETY: writable buffer of the supplied length and a live file descriptor.
    let n = unsafe {
        libc::fgetxattr(
            f.as_raw_fd(),
            KEY.as_ptr(),
            value.as_mut_ptr().cast(),
            value.len(),
        )
    };
    n == expected.len() as isize && value[..n as usize] == *expected.as_bytes()
}

#[cfg(target_os = "linux")]
pub fn same(f: &File, path: &Path) -> bool {
    f.metadata()
        .and_then(|a| Ok((a, fs::symlink_metadata(path)?)))
        .is_ok_and(|(a, b)| {
            b.is_file() && a.dev() == b.dev() && a.ino() == b.ino() && b.nlink() == 1
        })
}

/// Detect open descriptions *and mappings*, including mappings retained after
/// close. Unsupported filesystems and conflicting leases fail closed.
#[cfg(target_os = "linux")]
pub fn exclusive(f: &File) -> bool {
    // SAFETY: fcntl takes integer arguments here. F_SETOWN=0 avoids sending
    // SIGIO to the client if an opener competes with the short-lived lease.
    let fd = f.as_raw_fd();
    unsafe {
        if libc::fcntl(fd, libc::F_SETLEASE, libc::F_WRLCK) != 0 {
            return false;
        }
        libc::fcntl(fd, libc::F_SETOWN, 0) == 0
    }
}

#[cfg(target_os = "linux")]
pub fn leased(f: &File) -> bool {
    // SAFETY: F_GETLEASE has no additional argument. A conflicting open
    // starts a lease break and changes the observed state.
    unsafe { libc::fcntl(f.as_raw_fd(), libc::F_GETLEASE) == libc::F_WRLCK }
}

#[cfg(target_os = "linux")]
pub fn partial(f: &File, name: &str) -> bool {
    name.starts_with(".amd-part-") && owned(f, &format!("partial:{name}"))
}

#[cfg(target_os = "linux")]
pub fn space(dir: &File, need: u64) -> io::Result<()> {
    let mut info = std::mem::MaybeUninit::uninit();
    // SAFETY: fstatvfs fills the structure on success.
    if unsafe { libc::fstatvfs(dir.as_raw_fd(), info.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: checked success above.
    let info = unsafe { info.assume_init() };
    let available = info.f_bavail.saturating_mul(info.f_frsize);
    if available < need {
        return Err(io::Error::new(
            ErrorKind::StorageFull,
            format!("need {need} bytes, only {available} available"),
        ));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn open(path: &Path) -> io::Result<File> {
    File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

pub fn publish(
    path: &Path,
    kind: &str,
    size: u64,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let parent = path.parent().ok_or(ErrorKind::InvalidInput)?;
    #[cfg(target_os = "linux")]
    let dir = File::open(parent)?;
    #[cfg(target_os = "linux")]
    space(&dir, size)?;
    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let name = format!(".amd-part-{}-{now}-{id}", std::process::id());
    let tmp = parent.join(&name);
    let mut options = File::options();
    options.create_new(true).write(true);
    #[cfg(target_os = "linux")]
    options.mode(0o600);
    let mut f = options.open(&tmp)?;
    let result = (|| {
        #[cfg(target_os = "linux")]
        mark(&f, &format!("partial:{name}"))?;
        write(&mut f)?;
        if f.metadata()?.len() != size {
            return Err(ErrorKind::WriteZero.into());
        }
        #[cfg(target_os = "linux")]
        mark(&f, kind)?;
        f.sync_all()?;
        #[cfg(target_os = "linux")]
        {
            if !same(&f, &tmp) {
                return Err(ErrorKind::InvalidData.into());
            }
            let prior = match open(path) {
                Ok(old) if owned(&old, kind) && same(&old, path) && exclusive(&old) => Some(old),
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                _ => return Err(ErrorKind::AlreadyExists.into()),
            };
            // Same-directory publication under the session writer lease.
            if let Some(old) = prior {
                if !leased(&old) || !same(&old, path) || !owned(&old, kind) {
                    return Err(ErrorKind::WouldBlock.into());
                }
                fs::rename(&tmp, path)?;
            } else {
                use std::ffi::CString;
                use std::os::unix::ffi::OsStrExt;
                let from = CString::new(name)?;
                let to = CString::new(path.file_name().ok_or(ErrorKind::InvalidInput)?.as_bytes())?;
                // SAFETY: both names are NUL-terminated components relative
                // to the same live directory. Never replace a racing file.
                if unsafe {
                    libc::renameat2(
                        dir.as_raw_fd(),
                        from.as_ptr(),
                        dir.as_raw_fd(),
                        to.as_ptr(),
                        libc::RENAME_NOREPLACE,
                    )
                } != 0
                {
                    return Err(io::Error::last_os_error());
                }
            }
            dir.sync_all()?;
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = kind;
            fs::hard_link(&tmp, path)?;
            fs::remove_file(&tmp)?;
        }
        Ok(())
    })();
    #[cfg(target_os = "linux")]
    if result.is_err() && same(&f, &tmp) {
        let _ = fs::remove_file(&tmp);
    }
    result
}
