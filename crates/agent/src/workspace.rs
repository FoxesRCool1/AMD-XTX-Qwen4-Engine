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

mod apply;
pub(crate) mod exact;
mod git;
pub(crate) use git::git;
mod memo;
pub(crate) mod scan;

mod tree;
pub use tree::{Tree, fingerprint};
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
pub(crate) fn read(path: &Path) -> Result<String> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    read_file(f)
}
fn read_file(f: File) -> Result<String> {
    let m = f.metadata()?;
    ensure!(
        m.is_file() && m.nlink() == 1 && m.len() <= LIMIT as u64,
        "unsafe or oversized file"
    );
    let mut s = String::with_capacity(m.len() as usize);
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
        self.ensure_object(&id, b.as_ref())?;
        Ok(id)
    }
    // Callers supply the SHA-256 of these exact bytes. Tree caches both
    // together, so even a hit compares the full file without rehashing it.
    fn ensure_object(&self, id: &str, data: &[u8]) -> Result<()> {
        let path = self.0.join(id);
        // Exact comparison also catches damage on a writer-local hit.
        if !self.read_object(id).is_ok_and(|stored| stored == data) {
            artifact::publish(&path, &format!("object:{id}"), data.len() as u64, |f| {
                f.write_all(data)
            })?;
        }
        Ok(())
    }
    pub fn get(&self, id: &str) -> Result<Vec<u8>> {
        let b = self.read_object(id)?;
        ensure!(hash(&b) == id, "damaged object {id}");
        Ok(b)
    }
    fn read_object(&self, id: &str) -> Result<Vec<u8>> {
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

        Ok(b)
    }
    pub fn text(&self, id: &str) -> Result<String> {
        Ok(String::from_utf8(self.get(id)?)?)
    }
    pub fn edit(
        &self,
        t: &mut Tree,
        path: &str,
        version: &str,
        old: &str,
        new: &str,
    ) -> Result<String> {
        Self::check_destination(t, path)?;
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
        self.store_edit(t, path, result)
    }
    pub fn check_destination(t: &Tree, path: &str) -> Result<()> {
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
        Ok(())
    }
    pub fn store_edit(&self, t: &mut Tree, path: &str, result: String) -> Result<String> {
        ensure!(
            result.len() <= LIMIT && !result.contains('\0'),
            "invalid output"
        );
        let id = self.put(result)?;
        t.insert(path.into(), id.clone());
        Ok(id)
    }
    pub fn diff(&self, base: &Tree, t: &Tree) -> Result<String> {
        let mut out = String::new();
        if base == t {
            return Ok(out);
        }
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
