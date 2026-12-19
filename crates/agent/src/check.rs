//! A verified read-only materialization, no bind of the original project, no host home,
//! sockets, credentials, network or GPUs. Never retry outside the sandbox.
use super::*;
mod prepare;
mod staging;
pub(crate) use prepare::Prepared;
pub(crate) use staging::Staging;
use std::fs;
use tokio::{io::AsyncReadExt, process::Command};
use workspace::{Objects, Tree, fingerprint};

// Mirror the host loader paths. /lib64 may be distinct from /lib,
// a symlink into /usr, or absent on a 32-bit host.
pub(crate) const SYSTEM: &[&str] = &[
    "--ro-bind",
    "/usr",
    "/usr",
    "--symlink",
    "usr/bin",
    "/bin",
    "--ro-bind",
    "/lib",
    "/lib",
    "--ro-bind-try",
    "/lib64",
    "/lib64",
];

pub fn argv(check: &str) -> Result<&'static [&'static str]> {
    Ok(match check {
        "python" => &["/usr/bin/python3", "-B", "-m", "unittest", "discover", "-v"],
        "make" => &["/usr/bin/make", "-j1", "test"],
        "node" => &["/usr/bin/node", "--test"],
        _ => bail!("unknown check"),
    })
}
/// Ends a whole process group, unless the number is taken out because its leader has ended.
pub(crate) struct Guard(pub Option<i32>);
impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            // The child is group leader. Bubblewrap's PID namespace also tears
            // down processes that create their own process groups.
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
    }
}
/// At most 512 KiB of a stream, and how much is missing. A test run names its result in the last lines, so
/// the middle goes.
async fn output(mut pipe: impl tokio::io::AsyncRead + Unpin) -> Result<(Vec<u8>, usize)> {
    const HALF: usize = 256 * 1024;
    let mut buf = [0; 8192];
    let mut saved = Vec::new();
    let mut end = std::collections::VecDeque::<u8>::new();
    let mut missing = 0;
    loop {
        let n = pipe.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        let first = n.min(HALF - saved.len());
        saved.extend_from_slice(&buf[..first]);
        end.extend(&buf[first..n]);
        let over = end.len().saturating_sub(HALF);
        end.drain(..over);
        missing += over;
    }
    if missing > 0 {
        saved.extend(format!("\n[{missing} bytes left out]\n").bytes());
    }
    saved.extend(end);
    Ok((saved, missing))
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
pub(crate) struct Local<'a> {
    pub staging: &'a mut Staging,
    pub prepared: Option<Prepared>,
}

fn sandbox(tmp: &Path) -> Command {
    use std::process::Stdio;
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
        ])
        .args(SYSTEM)
        .args([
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
        .arg(tmp)
        .arg("/work")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    cmd
}

pub async fn run(
    obj: &Objects,
    tree: &Tree,
    omitted: &[String],
    check: &str,
    local: Local<'_>,
) -> Result<Value> {
    let args = argv(check)?;
    let start = Instant::now();
    let Local {
        staging,
        mut prepared,
    } = local;
    let empty = prepared.as_mut().and_then(|p| p.empty.take());
    let tmp = staging.prepare(obj, tree, empty)?;
    let prepared = prepared.filter(|p| check == "python" && p.matches(&tmp));
    #[cfg(feature = "probe4")]
    let reused = prepared.is_some();
    let (mut child, mut guard) = if let Some(worker) = prepared {
        worker.dispatch(&tmp).await?
    } else {
        let child = sandbox(&tmp)
            .args(["--chdir", "/work", "--"])
            .args(args)
            .stdin(std::process::Stdio::null())
            .spawn()?;
        let guard = Guard(child.id().map(|n| n as i32));
        (child, guard)
    };
    #[cfg(feature = "probe4")]
    let window = backend::probe4::dispatched(check, reused);
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (status, (mut log, cut), (err, cut_err)) =
        tokio::time::timeout(Duration::from_secs(60), async {
            tokio::try_join!(
                async { Ok::<_, anyhow::Error>(child.wait().await?) },
                output(stdout),
                output(stderr)
            )
        })
        .await
        .context("check timeout")??;
    #[cfg(feature = "probe4")]
    drop(window);
    guard.0 = None;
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
    let mut result = json!({"command":args,"scope":check,"environment":"bwrap-v1 /work","snapshot":fingerprint(tree),
        "exit":status.code(),"passed":valid && status.success(),"valid":valid,"finished":stamp(),
        "missing":missing,
        "duration_ms":start.elapsed().as_millis(),"artifact":obj.put(&log)?,"tail":excerpt::check(&s)});
    if cut + cut_err > 0 {
        result["left_out"] = json!(cut + cut_err);
    }
    Ok(result)
}

#[tokio::test]
async fn long_output_keeps_both_ends() {
    let all = |n: usize| (0..n).map(|i| (i % 251) as u8).collect::<Vec<_>>();
    for n in [0, 1, 262_144, 262_145, 524_288] {
        assert_eq!(output(&all(n)[..]).await.unwrap(), (all(n), 0));
    }
    let long = all(3_000_000);
    let (kept, missing) = output(&long[..]).await.unwrap();
    assert_eq!(missing, long.len() - 524_288);
    assert!(kept.starts_with(&long[..262_144]) && kept.ends_with(&long[long.len() - 262_144..]));
    let note = format!("\n[{missing} bytes left out]\n");
    assert_eq!(kept.len(), 524_288 + note.len());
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
