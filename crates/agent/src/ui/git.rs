use super::*;
use std::process::Stdio;
use std::sync::Arc;
use tokio::sync::{Notify, watch};

/// Pause between two looks while somebody types, and the longest one while nothing changes.
const SOON: Duration = Duration::from_secs(5);
const LATE: Duration = Duration::from_secs(60);

// A project can define clean filters in Git config. Without explicit project
// trust read refs only. No status, diff, hooks or fsmonitor in that mode.
async fn query(root: &Path, args: &[&str]) -> Option<String> {
    let child = tokio::process::Command::from(workspace::git(root))
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    // A filter that hangs is a child of Git and outlives it.
    let mut group = check::Guard(child.id().map(|n| n as i32));
    let out = tokio::time::timeout(Duration::from_secs(2), child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    group.0 = None;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}
async fn sample(root: &Path, trust: bool) -> Option<String> {
    let head = match query(root, &["symbolic-ref", "-q", "--short", "HEAD"]).await {
        Some(s) => s,
        None => query(root, &["rev-parse", "--short", "HEAD"]).await?,
    };
    if !trust {
        return Some(head);
    }
    let mut add = 0u64;
    let mut del = 0u64;
    let diff = query(
        root,
        &[
            "diff",
            "--numstat",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=all",
            "HEAD",
            "--",
        ],
    )
    .await;
    let Some(diff) = diff else { return Some(head) };
    for line in diff.lines() {
        let mut fields = line.split('\t');
        add += fields
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or_default();
        del += fields
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or_default();
    }
    Some(format!("{head} +{add} -{del}"))
}

/// Pause after a look that took `cost`: at most a twentieth of the time goes into Git, and a project in which
/// nothing changes is asked less and less often.
fn pause(last: Duration, cost: Duration, changed: bool) -> Duration {
    let least = (cost * 20).clamp(SOON, LATE);
    if changed {
        least
    } else {
        (last * 2).clamp(least, LATE)
    }
}

pub(super) struct Watch {
    pub line: watch::Receiver<String>,
    /// Somebody uses the terminal.
    pub used: Arc<Notify>,
}

pub(super) fn watch(root: PathBuf, trust: bool, shown: bool) -> Watch {
    let (tx, line) = watch::channel(String::new());
    let used = Arc::new(Notify::new());
    let key = used.clone();
    if shown && root.join(".git").exists() {
        tokio::spawn(async move {
            let mut wait = SOON;
            loop {
                let start = Instant::now();
                let value = sample(&root, trust).await.unwrap_or_default();
                let cost = start.elapsed();
                let changed = tx.send_if_modified(|s| {
                    let new = *s != value;
                    *s = value;
                    new
                });
                wait = pause(wait, cost, changed);
                let soon = tokio::time::Instant::from_std(start) + pause(SOON, cost, true);
                tokio::select! {
                    _ = tx.closed() => break,
                    _ = tokio::time::sleep(wait) => {}
                    _ = async { key.notified().await; tokio::time::sleep_until(soon).await } => wait = SOON,
                }
            }
        });
    }
    Watch { line, used }
}

#[test]
fn quiet_or_slow_projects_are_asked_less_often() {
    let quick = Duration::from_millis(5);
    let mut wait = SOON;
    let seen: Vec<_> = (0..5)
        .map(|_| {
            wait = pause(wait, quick, false);
            wait.as_secs()
        })
        .collect();
    assert_eq!(seen, [10, 20, 40, 60, 60]);
    assert_eq!(pause(wait, quick, true), SOON);
    assert_eq!(pause(SOON, Duration::from_secs(2), true).as_secs(), 40);
    assert_eq!(pause(SOON, Duration::from_secs(9), false), LATE);
}
