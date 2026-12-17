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
fn identity(f: &File) -> io::Result<(u64, u64)> {
    let m = f.metadata()?;
    // SAFETY: geteuid has no preconditions.
    if !m.is_file()
        || m.nlink() != 1
        || m.uid() != unsafe { libc::geteuid() }
        || m.mode() & 0o077 != 0
    {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok((m.dev(), m.ino()))
}

// Most ext4 inodes have room for this value without a second block.
// Retain the full device, inode and 256-bit object id. Only canonical
// lowercase hashes have a binary representation. Text tags stay readable.
#[cfg(target_os = "linux")]
fn tag((device, inode): (u64, u64), kind: &str) -> Vec<u8> {
    if let Some(key) = kind.strip_prefix("object:")
        && key.len() == 64
        && key
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    {
        let mut bytes = Vec::with_capacity(49);
        bytes.push(0);
        bytes.extend_from_slice(&device.to_le_bytes());
        bytes.extend_from_slice(&inode.to_le_bytes());
        for pair in key.as_bytes().chunks_exact(2) {
            let digit = |b: u8| {
                if b.is_ascii_digit() {
                    b - b'0'
                } else {
                    b - b'a' + 10
                }
            };
            bytes.push((digit(pair[0]) << 4) | digit(pair[1]));
        }
        bytes
    } else {
        format!("{device}:{inode}:{kind}").into_bytes()
    }
}

#[cfg(target_os = "linux")]
fn mark(f: &File, kind: &str) -> io::Result<()> {
    let value = tag(identity(f)?, kind);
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
    let Ok(id) = identity(f) else {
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
    if n <= 0 {
        return false;
    }
    let actual = &value[..n as usize];
    if actual[0] == 0 {
        actual == tag(id, kind)
    } else {
        actual == format!("{}:{}:{kind}", id.0, id.1).as_bytes()
    }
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

/// Whether another program has this file open for writing. Also `false` where leases are unsupported.
#[cfg(target_os = "linux")]
pub fn being_written(f: &File) -> bool {
    try_being_written(f).unwrap_or(false)
}

/// Distinguish a writer from a failed lease probe. Replacement requires a verified negative.
#[cfg(target_os = "linux")]
pub fn try_being_written(f: &File) -> io::Result<bool> {
    let fd = f.as_raw_fd();
    // SAFETY: integer arguments and a live descriptor. An opener that meets the short lease makes the
    // kernel send SIGIO, which would end the process. Nothing here uses that signal.
    unsafe {
        libc::signal(libc::SIGIO, libc::SIG_IGN);
        if libc::fcntl(fd, libc::F_SETLEASE, libc::F_RDLCK) != 0 {
            let error = io::Error::last_os_error();
            return if error.kind() == ErrorKind::WouldBlock {
                Ok(true)
            } else {
                Err(error)
            };
        }
        if libc::fcntl(fd, libc::F_SETLEASE, libc::F_UNLCK) != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(false)
}

/// Extended attributes, access lists included. Only those the system reserves for itself may be missing.
#[cfg(target_os = "linux")]
pub fn copy_attributes(from: &File, to: &File) -> io::Result<()> {
    // The limits of the kernel for a list and for a value.
    let mut names = vec![0u8; 1 << 16];
    let mut value = vec![0u8; 1 << 16];
    // SAFETY: live descriptors, terminated names and writable buffers of the given length.
    let n = unsafe { libc::flistxattr(from.as_raw_fd(), names.as_mut_ptr().cast(), names.len()) };
    if n < 0 {
        let e = io::Error::last_os_error();
        let none = e.raw_os_error() == Some(libc::EOPNOTSUPP);
        return if none { Ok(()) } else { Err(e) };
    }
    for name in names[..n as usize].split_inclusive(|&b| b == 0) {
        let key = std::ffi::CStr::from_bytes_with_nul(name).map_err(io::Error::other)?;
        let failed = unsafe {
            let len = libc::fgetxattr(
                from.as_raw_fd(),
                key.as_ptr(),
                value.as_mut_ptr().cast(),
                value.len(),
            );
            len < 0
                || libc::fsetxattr(
                    to.as_raw_fd(),
                    key.as_ptr(),
                    value.as_ptr().cast(),
                    len as usize,
                    0,
                ) != 0
        };
        if failed && !name.starts_with(b"security.") && !name.starts_with(b"trusted.") {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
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

#[cfg(target_os = "linux")]
#[test]
fn compact_tag_binds_identity_and_all_digest_bytes() {
    let kind = format!("object:{}", "0f".repeat(32));
    let bytes = tag((12, 34), &kind);
    assert_eq!(bytes.len(), 49);
    assert_eq!(&bytes[17..], &[15; 32]);
    assert_ne!(bytes, tag((12, 35), &kind));
    assert_ne!(bytes, tag((13, 34), &kind));
    assert_ne!(bytes, tag((12, 34), &kind.replace('f', "F")));
    assert_ne!(
        bytes,
        tag((12, 34), &format!("object:{}0e", "0f".repeat(31)))
    );
    assert_eq!(tag((12, 34), "partial:x"), b"12:34:partial:x");
}
