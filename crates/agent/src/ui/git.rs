use super::*;

// A project can define clean filters in Git config. Without explicit project
// trust read refs only. No status, diff, hooks or fsmonitor in that mode.
async fn query(root: &Path, args: &[&str]) -> Option<String> {
    let out = tokio::process::Command::new("/usr/bin/git")
        .current_dir(root)
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .kill_on_drop(true)
        .args([
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .await
        .ok()?;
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
pub(super) fn watch(root: PathBuf, trust: bool) -> tokio::sync::watch::Receiver<String> {
    let (tx, rx) = tokio::sync::watch::channel(String::new());
    if root.join(".git").exists() {
        tokio::spawn(async move {
            loop {
                let value = tokio::time::timeout(Duration::from_secs(2), sample(&root, trust))
                    .await
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                tx.send_if_modified(|s| {
                    if s == &value {
                        false
                    } else {
                        *s = value;
                        true
                    }
                });
                tokio::select! {_=tx.closed()=>break,_=tokio::time::sleep(Duration::from_secs(5))=>{}}
            }
        });
    }
    rx
}
