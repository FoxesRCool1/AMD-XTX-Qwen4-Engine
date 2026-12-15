//! A snapshot is an ordered map of paths to immutable objects. No git hooks,
//! ignored executables or project configuration run during capture.
use super::*;
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::{
    fs::{MetadataExt, OpenOptionsExt},
    io::AsRawFd,
};

pub type Tree = BTreeMap<String, String>;
pub fn fingerprint(t: &Tree) -> String {
    hash(serde_json::to_vec(t).unwrap())
}
const LIMIT: usize = 1 << 20;
pub fn path_ok(path: &str) -> bool {
    path.len() <= 512
        && path.split('/').count() <= 32
        && path.split('/').all(|name| {
            let n = name.to_ascii_lowercase();
            !n.is_empty()
                && !n.starts_with(['.', '-'])
                && !n.contains(['\\', ':'])
                && !n.chars().any(char::is_control)
                && !matches!(
                    n.as_str(),
                    "target"
                        | "node_modules"
                        | "vendor"
                        | "venv"
                        | "dist"
                        | "build"
                        | "runs"
                        | "output"
                        | "__pycache__"
                        | "id_rsa"
                        | "id_ed25519"
                )
                && ![
                    "secret",
                    "config.json",
                    "settings.json",
                    "config.toml",
                    "config.yaml",
                    "config.yml",
                    "key.json",
                    "local.json",
                    "local.yaml",
                    "local.yml",
                    "local.toml",
                    "token.json",
                    "env.json",
                    "env.yaml",
                    "token.txt",
                    "credential",
                    "private",
                    "password",
                    "api_key",
                    "apikey",
                    "auth.json",
                    "config.local",
                ]
                .iter()
                .any(|k| n.contains(k))
        })
        && kind_ok(path)
}
/// The file-name and extension allowlist alone, without the name filter.
fn kind_ok(path: &str) -> bool {
    matches!(
        path.rsplit('/').next().unwrap(),
        "Makefile" | "Dockerfile" | "CMakeLists.txt" | "Cargo.lock"
    ) || matches!(
        path.rsplit('.').next().unwrap(),
        "rs" | "toml"
            | "md"
            | "txt"
            | "py"
            | "js"
            | "ts"
            | "go"
            | "cpp"
            | "c"
            | "h"
            | "hpp"
            | "java"
            | "sh"
            | "css"
            | "html"
            | "comp"
            | "glsl"
            | "tsx"
            | "jsx"
            | "rb"
            | "swift"
            | "zig"
            | "kt"
            | "sql"
            | "xml"
            | "yaml"
            | "yml"
            | "json"
    )
}
/// A source-like path that a snapshot leaves out: filtered by name, oversized or
/// refused by content. Hidden paths are configuration and are never reported.
fn reportable(path: &str) -> bool {
    kind_ok(path) && !path.split('/').any(|name| name.starts_with('.'))
}
/// Paths recorded per snapshot. The count bounds every saved state.
const OMITTED: usize = 512;
fn dir(p: &Path) -> Result<File> {
    Ok(OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(p)?)
}
fn fd(f: &File) -> PathBuf {
    format!("/proc/self/fd/{}", f.as_raw_fd()).into()
}
fn read(path: &Path) -> Result<String> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let m = f.metadata()?;
    ensure!(
        m.is_file() && m.nlink() == 1 && m.len() <= LIMIT as u64,
        "unsafe or oversized file"
    );
    let mut s = String::new();
    f.take((LIMIT + 1) as u64).read_to_string(&mut s)?;
    ensure!(
        s.len() <= LIMIT && !s.contains('\0') && !s.contains("PRIVATE KEY-----"),
        "unsafe content"
    );
    Ok(s)
}
/// The process umask, read without changing it. 022 if the kernel does not report it.
fn umask() -> u32 {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            let line = s.lines().find_map(|l| l.strip_prefix("Umask:"))?;
            u32::from_str_radix(line.trim(), 8).ok()
        })
        .unwrap_or(0o022)
}
#[derive(Clone)]
pub struct Objects(pub PathBuf);
impl Objects {
    pub fn put(&self, b: impl AsRef<[u8]>) -> Result<String> {
        let id = hash(&b);
        let path = self.0.join(&id);
        // A caller can regenerate a missing or damaged memo. Never treat
        // mere existence as proof that an object is already durable.
        if !path.exists() || self.get(&id).is_err() {
            let tmp = self.0.join(format!(
                ".{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let mut f = File::create_new(&tmp)?;
            f.write_all(b.as_ref())?;
            f.sync_all()?;
            fs::rename(tmp, path)?;
        }
        Ok(id)
    }
    pub fn get(&self, id: &str) -> Result<Vec<u8>> {
        ensure!(
            id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()),
            "bad object id"
        );
        let mut f = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.0.join(id))?;
        ensure!(f.metadata()?.is_file(), "not a regular object");
        let mut b = Vec::new();
        f.read_to_end(&mut b)?;
        ensure!(hash(&b) == id, "damaged object {id}");
        Ok(b)
    }
    pub fn text(&self, id: &str) -> Result<String> {
        Ok(String::from_utf8(self.get(id)?)?)
    }
    /// The snapshot, and the source-like files it leaves out (see [`reportable`]).
    /// One unreadable file never refuses the whole workspace.
    pub fn capture(&self, root: &Path) -> Result<(Tree, Vec<String>)> {
        Self::scan(root, |text| self.put(text))
    }

    /// Check for external edits without recording new user content.
    pub fn inspect(root: &Path) -> Result<(Tree, Vec<String>)> {
        Self::scan(root, |text| Ok(hash(text)))
    }

    fn scan(root: &Path, record: impl Fn(&str) -> Result<String>) -> Result<(Tree, Vec<String>)> {
        let mut tree = Tree::new();
        let mut omitted = std::collections::BTreeSet::new();
        // Limit Git workspaces to the index plus nonignored untracked paths.
        // Never ask Git to run a monitor, filters, diff helpers or hooks.
        let listed = if root.join(".git").exists() {
            let out = std::process::Command::new("/usr/bin/git")
                .current_dir(root)
                .env_clear()
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .args([
                    "--no-optional-locks",
                    "-c",
                    "core.fsmonitor=false",
                    "-c",
                    "core.hooksPath=/dev/null",
                    "ls-files",
                    "-co",
                    "--exclude-standard",
                    "-z",
                ])
                .output()?;
            ensure!(out.status.success(), "cannot enumerate project");
            Some(
                out.stdout
                    .split(|b| *b == 0)
                    .map(|p| p.to_owned())
                    .collect::<std::collections::HashSet<_>>(),
            )
        } else {
            None
        };
        let mut pending = vec![(dir(root)?, String::new())];
        let mut total = 0;
        while let Some((parent, prefix)) = pending.pop() {
            for entry in fs::read_dir(fd(&parent))? {
                let e = entry?;
                let Ok(name) = e.file_name().into_string() else {
                    continue;
                };
                let key = format!("{prefix}{name}");
                let ty = e.file_type()?;
                if ty.is_dir() && path_ok(&format!("{key}/x.rs")) && !e.path().join(".git").exists()
                {
                    pending.push((dir(&e.path())?, format!("{key}/")));
                    ensure!(
                        pending.len() < 1024,
                        "too many directories, choose a smaller workspace"
                    );
                } else if ty.is_file()
                    && path_ok(&key)
                    && listed
                        .as_ref()
                        .is_none_or(|files| files.contains(key.as_bytes()))
                {
                    // Oversized, linked, binary or key material: leave it out.
                    let Ok(s) = read(&e.path()) else {
                        if reportable(&key) {
                            omitted.insert(key);
                        }
                        continue;
                    };
                    total += s.len();
                    ensure!(
                        total <= 64 << 20 && tree.len() < 20000,
                        "choose a smaller workspace"
                    );
                    tree.insert(key, record(&s)?);
                } else if ty.is_file() && listed.is_none() && reportable(&key) {
                    omitted.insert(key);
                }
            }
        }
        // Git names every project file, including those below a skipped directory.
        for path in listed.iter().flatten() {
            if let Ok(path) = std::str::from_utf8(path)
                && !path.is_empty()
                && reportable(path)
                && !tree.contains_key(path)
            {
                omitted.insert(path.to_owned());
            }
        }
        Ok((tree, omitted.into_iter().take(OMITTED).collect()))
    }
    pub fn edit(
        &self,
        t: &mut Tree,
        path: &str,
        version: &str,
        old: &str,
        new: &str,
    ) -> Result<String> {
        ensure!(path_ok(path), "path denied");
        if let Some((parent, _)) = path.rsplit_once('/') {
            let prefix = format!("{parent}/");
            ensure!(
                t.range(prefix.clone()..)
                    .next()
                    .is_some_and(|(k, _)| k.starts_with(&prefix)),
                "parent directory not in snapshot"
            );
        }
        let current = t.get(path).map(String::as_str).unwrap_or("new");
        ensure!(version == current, "version conflict, read again");
        let result = if current == "new" {
            ensure!(old.is_empty(), "new file needs empty old");
            new.to_owned()
        } else {
            let s = self.text(current)?;
            // An empty match has one insertion point only in an empty file.
            ensure!(
                (s.is_empty() && old.is_empty())
                    || (!old.is_empty() && s.matches(old).count() == 1),
                "old must match exactly once"
            );
            s.replacen(old, new, 1)
        };
        ensure!(
            result.len() <= LIMIT && !result.contains('\0'),
            "invalid output"
        );
        let id = self.put(result)?;
        t.insert(path.into(), id.clone());
        Ok(id)
    }
    // Human-only, one path per apply. Re-open each component without following links.
    pub fn apply(&self, root: &Path, base: &Tree, t: &Tree, path: &str) -> Result<()> {
        ensure!(
            path_ok(path) && base.get(path) != t.get(path),
            "no applicable change"
        );
        let mut parent = dir(root)?;
        let mut parts = path.split('/').peekable();
        while let Some(part) = parts.next() {
            if parts.peek().is_some() {
                parent = dir(&fd(&parent).join(part))?;
                continue;
            }
            let dst = fd(&parent).join(part);
            let tmp = fd(&parent).join(format!(".amd-agent-{}", std::process::id()));
            let mut f = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?;
            let result = (|| -> Result<()> {
                f.write_all(&self.get(&t[path])?)?;
                f.sync_all()?;
                if let Some(id) = base.get(path) {
                    ensure!(hash(read(&dst)?) == *id, "version conflict in {path}");
                    f.set_permissions(dst.symlink_metadata()?.permissions())?;
                    fs::rename(&tmp, dst)?;
                } else {
                    use std::os::unix::fs::PermissionsExt;
                    f.set_permissions(fs::Permissions::from_mode(0o666 & !umask()))?;
                    fs::hard_link(&tmp, dst)?;
                }
                parent.sync_all()?;
                Ok(())
            })();
            let _ = fs::remove_file(tmp);
            return result;
        }
        bail!("missing destination")
    }
    pub fn diff(&self, base: &Tree, t: &Tree) -> Result<String> {
        let mut out = String::new();
        for (p, id) in t {
            if base.get(p) == Some(id) {
                continue;
            }
            let old = base.get(p);
            let label = old.map_or_else(|| "/dev/null".into(), |_| format!("a/{p}"));
            let a = old.map_or_else(|| PathBuf::from("/dev/null"), |h| self.0.join(h));
            let d = std::process::Command::new("/usr/bin/diff")
                .env_clear()
                .args(["-u", "--label", &label, "--label", &format!("b/{p}")])
                .arg(a)
                .arg(self.0.join(id))
                .output()?;
            // 0 = no line differs: a new empty file. It still belongs in the diff.
            ensure!(matches!(d.status.code(), Some(0 | 1)), "diff failed");
            if d.stdout.is_empty() {
                out.push_str(&format!("--- {label}\n+++ b/{p}\n"));
            }
            out.push_str(std::str::from_utf8(&d.stdout)?);
        }
        Ok(out)
    }
}
