//! A fresh materialization, no bind of the original project, no host home,
//! sockets, credentials, network or GPUs. Never retry outside the sandbox.
use super::*;
use std::fs;
use tokio::{io::AsyncReadExt, process::Command};
use workspace::{Objects, Tree, fingerprint};

pub fn argv(check: &str) -> Result<&'static [&'static str]> {
    Ok(match check {
        "python" => &["/usr/bin/python3", "-B", "-m", "unittest", "discover", "-v"],
        "make" => &["/usr/bin/make", "-j1", "test"],
        "node" => &["/usr/bin/node", "--test"],
        _ => bail!("unknown check"),
    })
}
struct Guard(PathBuf, Option<i32>);
impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(pid) = self.1 {
            // The child is group leader. Bubblewrap's PID namespace also tears
            // down processes that create their own process groups.
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}
async fn output(mut pipe: impl tokio::io::AsyncRead + Unpin) -> Result<Vec<u8>> {
    let mut buf = [0; 8192];
    let mut saved = Vec::new();
    loop {
        let n = pipe.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        saved.extend_from_slice(&buf[..n.min((512 * 1024) - saved.len())]);
    }
    Ok(saved)
}
/// Left-out files that the output of a failed check names: by path, by file name or as
/// a quoted module (`'pkg.mod'`). Such a failure says nothing about the change.
fn missing<'a>(log: &str, omitted: &'a [String]) -> Vec<&'a str> {
    omitted
        .iter()
        .map(String::as_str)
        .filter(|path| {
            let name = path.rsplit('/').next().unwrap();
            let module = path.rsplit_once('.').map_or(*path, |(stem, _)| stem);
            let module = module.strip_suffix("/__init__").unwrap_or(module);
            let module = module.replace('/', ".");
            log.contains(path)
                || (name != "__init__.py" && log.contains(name))
                || log.contains(&format!("'{module}'"))
                || log.contains(&format!("\"{module}\""))
        })
        .take(16)
        .collect()
}
pub async fn run(obj: &Objects, tree: &Tree, omitted: &[String], check: &str) -> Result<Value> {
    let args = argv(check)?;
    let start = Instant::now();
    let tmp = obj
        .0
        .join(format!("check-{}-{}", std::process::id(), stamp()));
    fs::create_dir(&tmp)?;
    let mut guard = Guard(tmp.clone(), None);
    for (p, id) in tree {
        ensure!(workspace::path_ok(p), "unsafe snapshot");
        let dest = tmp.join(p);
        fs::create_dir_all(dest.parent().unwrap())?;
        fs::write(dest, obj.get(id)?)?;
    }
    let mut cmd = Command::new("/usr/bin/prlimit");
    cmd.env_clear()
        .env("PATH", "/usr/bin")
        .env("LANG", "C.UTF-8")
        .args([
            "--cpu=30",
            "--fsize=8388608",
            "--nofile=256",
            "--as=2147483648",
            "--",
            "/usr/bin/bwrap",
            "--unshare-all",
            "--unshare-user",
            "--disable-userns",
            "--die-with-parent",
            "--ro-bind",
            "/usr",
            "/usr",
            "--symlink",
            "usr/bin",
            "/bin",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib",
            "/lib64",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--size",
            "67108864",
            "--tmpfs",
            "/tmp",
            "--ro-bind",
        ])
        .arg(&tmp)
        .args(["/work", "--chdir", "/work", "--"])
        .args(args);
    use std::process::Stdio;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()?;
    guard.1 = child.id().map(|n| n as i32);
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (status, mut log, err) = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::try_join!(
            async { Ok::<_, anyhow::Error>(child.wait().await?) },
            output(stdout),
            output(stderr)
        )
    })
    .await
    .context("check timeout")??;
    guard.1 = None;
    log.extend(err);
    let s = String::from_utf8_lossy(&log);
    let scope_seen = match check {
        "python" => s.lines().any(|line| {
            line.strip_prefix("Ran ")
                .and_then(|v| v.split_whitespace().next())
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|n| n > 0)
        }),
        "node" => !s.contains("tests 0") && !s.contains("1..0"),
        _ => true,
    };
    let missing = if status.success() {
        vec![]
    } else {
        missing(&s, omitted)
    };
    let valid =
        scope_seen && missing.is_empty() && !s.starts_with("bwrap:") && !s.starts_with("prlimit:");
    Ok(
        json!({"command":args,"scope":check,"environment":"bwrap-v1 /work","snapshot":fingerprint(tree),
        "exit":status.code(),"passed":valid && status.success(),"valid":valid,"finished":stamp(),
        "missing":missing,
        "duration_ms":start.elapsed().as_millis(),"artifact":obj.put(&log)?,"tail":tail(&s,2048)}),
    )
}

#[test]
fn failures_naming_left_out_files_are_not_evidence() {
    let omitted: Vec<String> = ["app/password_reset.py", "build/__init__.py", "config.json"]
        .map(String::from)
        .into();
    let hit = |log| missing(log, &omitted);
    assert_eq!(
        hit("ModuleNotFoundError: No module named 'app.password_reset'"),
        ["app/password_reset.py"]
    );
    assert_eq!(hit("No module named 'build'"), ["build/__init__.py"]);
    assert_eq!(
        hit("FileNotFoundError: 'data/config.json'"),
        ["config.json"]
    );
    assert!(hit("File \"/work/pkg/__init__.py\", line 3\nAssertionError: 1 != 2").is_empty());
}
