//! Test-only transport. No workspace paths, command arguments, configuration
//! or remotes from the user or the model. Only the file transport is enabled.
use super::*;
use std::os::unix::fs::DirBuilderExt;
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

pub(super) struct Repo(pub PathBuf);

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Repo {
    pub fn new() -> Result<Self> {
        let path = PathBuf::from(format!("/tmp/h20-demo-{}-{}", std::process::id(), stamp()));
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }

    fn git(&self, cwd: &str, args: &[&str]) -> Command {
        let mut c = Command::new("/usr/bin/git");
        c.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &self.0)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TRACE2_EVENT", self.0.join("trace.jsonl"))
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_CEILING_DIRECTORIES", &self.0)
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "user.name=H20 Fixture",
                "-c",
                "user.email=h20@example.org",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(self.0.join(cwd))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        c
    }

    pub async fn read(&self, cwd: &str, args: &[&str]) -> Result<String> {
        let out =
            tokio::time::timeout(Duration::from_secs(10), self.git(cwd, args).output()).await??;
        ensure!(
            out.status.success(),
            "git {} failed ({})",
            args[0],
            out.status
        );
        Ok(String::from_utf8(out.stdout)?.trim().to_owned())
    }

    pub async fn create(&self, red: bool) -> Result<String> {
        self.read("", &["init", "-b", "main", "seed"]).await?;
        self.read("seed", &["commit", "--allow-empty", "-m", "fixture"])
            .await?;
        self.read("", &["clone", "--bare", "seed", "origin.git"])
            .await?;
        for dir in ["one", "two"] {
            self.read("", &["clone", "origin.git", dir]).await?;
        }
        self.read("one", &["switch", "-c", "feature"]).await?;
        fs::write(self.0.join("one/value"), if red { "red" } else { "green" })?;
        self.read("one", &["add", "value"]).await?;
        self.remote().await
    }

    pub async fn remote(&self) -> Result<String> {
        self.read("origin.git", &["rev-parse", "--verify", "refs/heads/main"])
            .await
    }

    pub async fn commit(
        &self,
        j: &Journal,
        gate: &tokio::sync::Notify,
        fail: bool,
    ) -> Result<String> {
        ensure!(!j.stopped(), "stopped");
        let mut child = self
            .git("one", &["commit", "-F", "-"])
            .stdin(Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().unwrap();
        notice(j, 0, "barrier", "Commit waiting for /proceed").await;
        tokio::time::timeout(Duration::from_secs(60), gate.notified()).await?;
        ensure!(!j.stopped(), "stopped");
        if !fail {
            stdin.write_all(b"synthetic change\n").await?;
        }
        drop(stdin);
        ensure!(child.wait().await?.success(), "commit failed");
        self.head().await
    }

    pub async fn head(&self) -> Result<String> {
        self.read("one", &["rev-parse", "--verify", "HEAD"]).await
    }

    pub async fn verify(&self, expected: &str, branch: &str) -> Result<()> {
        let path = self.0.join("one");
        ensure!(
            path.canonicalize()? == path
                && self.read("one", &["rev-parse", "--show-toplevel"]).await?
                    == path.to_str().unwrap(),
            "worktree changed"
        );
        ensure!(
            self.read("one", &["symbolic-ref", "HEAD"]).await? == format!("refs/heads/{branch}"),
            "wrong target"
        );
        ensure!(
            self.head().await? == expected
                && self
                    .read("one", &["status", "--porcelain"])
                    .await?
                    .is_empty(),
            "changed worktree or HEAD"
        );
        Ok(())
    }

    pub async fn publish(&self, j: &Journal, base: &str, oid: &str, selected: bool) -> Result<()> {
        let remote = self.0.join("origin.git");
        let target = remote.to_str().unwrap();
        ensure!(
            self.read("one", &["remote"]).await?
                == if selected { "origin\nother" } else { "origin" }
                && self
                    .read("one", &["remote", "get-url", "--push", "--all", "origin"])
                    .await?
                    == target
                && remote.canonicalize()? == remote,
            "ambiguous or changed remote"
        );
        self.verify(oid, "main").await?;
        self.read("one", &["merge-base", "--is-ancestor", base, oid])
            .await?;
        ensure!(self.remote().await? == base, "remote diverged");
        ensure!(!j.stopped(), "stopped");
        // Use the verified object, never HEAD, a default push refspec or force.
        let result = self
            .read(
                "one",
                &[
                    "push",
                    "--no-follow-tags",
                    target,
                    &format!("{oid}:refs/heads/main"),
                ],
            )
            .await;
        // A dropped acknowledgement is never a reason to retry an effect.
        if self.remote().await? == oid {
            return Ok(());
        }
        result?;
        bail!("remote result unconfirmed")
    }
}
