#![cfg(target_os = "linux")]
use std::{
    fs,
    io::{self, Write},
    process::Command,
};

#[test]
fn crash_recovery_and_full_volume() {
    if let Some(dir) = std::env::var_os("ARTIFACT_TEST_CHILD") {
        let path = std::path::PathBuf::from(dir).join("native.ckpt");
        artifact::publish(&path, "checkpoint", 4096, |f| {
            f.write_all(b"partial")?;
            f.sync_all()?;
            // Simulate abrupt process death, with no destructor or core dump.
            // SAFETY: this test process only signals itself.
            unsafe {
                libc::raise(libc::SIGKILL);
            }
            unreachable!()
        })
        .unwrap();
        unreachable!();
    }
    let dir = std::env::temp_dir().join(format!("artifact-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("native.ckpt");
    let history = dir.join("history.sqlite");
    fs::write(&history, b"persistent").unwrap();
    let save = |bytes: &[u8]| {
        artifact::publish(&path, "checkpoint", bytes.len() as u64, |f| {
            f.write_all(bytes)
        })
    };
    save(b"good").unwrap();
    let err = artifact::publish(&path, "checkpoint", u64::MAX, |_| {
        panic!("called despite preflight")
    })
    .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::StorageFull);
    let err = artifact::publish(&path, "checkpoint", 5, |f| {
        f.write_all(b"abc")?;
        Err(io::Error::from_raw_os_error(libc::ENOSPC))
    })
    .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::StorageFull);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash_recovery_and_full_volume"])
        .env("ARTIFACT_TEST_CHILD", &dir)
        .current_dir(&dir)
        .status()
        .unwrap();
    use std::os::unix::process::ExitStatusExt;
    assert_eq!(status.signal(), Some(libc::SIGKILL));
    let orphan = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .find(|e| e.file_name().to_string_lossy().starts_with(".amd-part-"))
        .unwrap();
    assert!(artifact::owned(
        &artifact::open(&orphan.path()).unwrap(),
        &format!("partial:{}", orphan.file_name().to_string_lossy())
    ));
    assert_eq!(fs::read(&path).unwrap(), b"good");
    save(b"new").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"new");
    assert_eq!(fs::read(&history).unwrap(), b"persistent");
    fs::remove_dir_all(dir).unwrap();
}
