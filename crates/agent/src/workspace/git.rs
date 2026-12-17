//! Every call of Git by the agent goes through here.
use super::*;

/// The only way the agent calls Git. The configuration of the project is not trusted: no monitor and
/// no hook runs. Git also fetches missing objects of a partial clone by itself, and the remote in
/// `.git/config` can be a command, so no transport is allowed.
pub(crate) fn git(root: &Path) -> std::process::Command {
    let mut command = std::process::Command::new("/usr/bin/git");
    command
        .current_dir(root)
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        // Git before 2.44 does not know the first variable. There the fetch fails at the second.
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .args([
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
        ]);
    command
}

#[test]
fn a_project_cannot_start_a_program_through_its_remote() {
    use std::os::unix::fs::PermissionsExt;
    let base = std::env::temp_dir().join(format!("agent-git-{}", std::process::id()));
    let root = base.join("project");
    fs::create_dir_all(root.join("out")).unwrap();
    let plain = |args: &[&str]| {
        let out = std::process::Command::new("/usr/bin/git")
            .current_dir(&root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", &base)
            .args(["-c", "user.name=T", "-c", "user.email=t@example.org"])
            .args(args)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    plain(&["init", "-q"]);
    fs::write(root.join("a.py"), "x = 1\n").unwrap();
    fs::write(root.join("out/b.py"), "x = 1\n").unwrap();
    plain(&["add", "-A"]);
    plain(&["commit", "-qm", "First"]);
    // A missing object makes Git ask the remote, and this remote is a command.
    let blob = plain(&["rev-parse", "HEAD:a.py"]);
    fs::remove_file(root.join(".git/objects").join(&blob[..2]).join(&blob[2..])).unwrap();
    let (script, trace) = (base.join("remote"), base.join("ran"));
    fs::write(&script, format!("#!/bin/sh\ntouch {}\n", trace.display())).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    for (key, value) in [
        ("core.repositoryFormatVersion", "1"),
        ("extensions.partialClone", "origin"),
        ("remote.origin.promisor", "true"),
        ("remote.origin.url", &format!("ext::{}", script.display())),
        ("protocol.ext.allow", "always"),
    ] {
        plain(&["config", key, value]);
    }
    let look = ["cat-file", "-p", "HEAD:a.py"];
    assert!(!git(&root).args(look).output().unwrap().status.success());
    assert!(!trace.exists(), "the project started a program");
    // Older versions of Git ignore the first variable.
    let mut older = git(&root);
    older.env_remove("GIT_NO_LAZY_FETCH").args(look);
    assert!(!older.output().unwrap().status.success());
    assert!(!trace.exists(), "only the first barrier works");
    plain(&look);
    assert!(trace.exists(), "the trap itself does not work");
    fs::remove_dir_all(base).unwrap();
}
