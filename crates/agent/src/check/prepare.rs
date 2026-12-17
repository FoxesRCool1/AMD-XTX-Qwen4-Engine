//! Optional, single-use Python startup. No test discovery or project import
//! until dispatch. Losing the turn closes stdin and kills the sandbox group.
use super::*;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::process::Child;

// CPython imports sitecustomize before adding the current directory for -m.
// The only extra path is private tmpfs. Even an unavailable startup hook
// leaves discovery in empty /tmp. Never send a release without the handshake.
// Preserve local module shadowing by starting cold inside the same sandbox
// when a project name collides with any preloaded module.
const INIT: &str = r#"import os, sys
try:
    os.unlink('/tmp/sitecustomize.py')
    del os.environ['PYTHONPATH']
    sys.path.remove('/tmp')
    old = set(sys.modules)
    import unittest, locale, shutil
    os.write(1, b'waiting\n')
    permit = sys.stdin.buffer.readline(100)
    if not permit:
        os._exit(125)
    st = os.stat('/work')
    if permit != ('%d %d\n' % (st.st_dev, st.st_ino)).encode():
        os._exit(125)
    null = os.open('/dev/null', os.O_RDONLY | os.O_CLOEXEC)
    os.dup2(null, 0)
    os.close(null)
    os.chdir('/work')
    loaded = {name.split('.')[0] for name in set(sys.modules) - old}
    if any(entry.split('.')[0] in loaded for entry in os.listdir('.')):
        os.execv(sys.executable, sys.orig_argv)
except BaseException:
    os._exit(125)
"#;

pub(crate) struct Prepared {
    guard: Guard,
    child: Child,
    pub(super) empty: Option<staging::Staged>,
    path: PathBuf,
    identity: (u64, u64),
}

impl Prepared {
    pub(super) fn matches(&self, path: &Path) -> bool {
        self.path == path
    }

    pub(crate) fn start(obj: &Objects, tree: &Tree, stage: &Staging) -> Result<Self> {
        let current = stage.matching(tree);
        let empty = if current.is_some() {
            None
        } else {
            Some(staging::Staged::new(obj, fingerprint(tree))?)
        };
        let dir = current
            .or(empty.as_ref())
            .context("missing check directory")?;
        let path = dir.path.clone();
        let identity = dir.identity()?;
        let mut cmd = sandbox(&path);
        // Hand the hook to Bubblewrap over a private pipe, never a project path.
        ensure!(INIT.len() <= libc::PIPE_BUF, "startup hook too large");
        let (reader, mut writer) = std::io::pipe()?;
        writer.write_all(INIT.as_bytes())?;
        drop(writer);
        let fd = reader.as_raw_fd();
        cmd.env("PYTHONPATH", "/tmp")
            .args([
                "--file",
                &fd.to_string(),
                "/tmp/sitecustomize.py",
                "--chdir",
                "/tmp",
                "--",
            ])
            .args(argv("python")?)
            .stdin(Stdio::piped());
        // SAFETY: reader stays owned until spawn returns. Only fcntl is
        // performed between fork and exec. The parent keeps CLOEXEC.
        unsafe {
            cmd.pre_exec(move || {
                if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = cmd.spawn()?;
        Ok(Self {
            guard: Guard(child.id().map(|id| id as i32)),
            child,
            empty,
            path,
            identity,
        })
    }

    pub(super) async fn dispatch(mut self, path: &Path) -> Result<(Child, Guard)> {
        let mut ready = [0; 8];
        let stdout = self.child.stdout.as_mut().context("missing check pipe")?;
        tokio::time::timeout(Duration::from_secs(5), stdout.read_exact(&mut ready)).await??;
        ensure!(
            &ready == b"waiting\n" && path == self.path,
            "invalid check preparation"
        );
        let meta = path.symlink_metadata()?;
        ensure!(
            meta.is_dir() && (meta.dev(), meta.ino()) == self.identity,
            "changed check tree"
        );
        let (dev, ino) = self.identity;
        let permit = format!("{dev} {ino}\n");
        let mut stdin = self.child.stdin.take().context("missing check input")?;
        stdin.write_all(permit.as_bytes()).await?;
        Ok((self.child, self.guard))
    }
}
