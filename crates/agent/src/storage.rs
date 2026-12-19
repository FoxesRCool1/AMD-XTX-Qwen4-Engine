//! Linux inventory. Walk fixed session levels through pinned directory
//! descriptors. Never open a database for writing, even to create a WAL.
use super::*;
use std::collections::HashSet;
use std::fs::{File, Metadata};
use std::io::Read;
use std::os::{
    fd::AsRawFd,
    unix::fs::{MetadataExt, OpenOptionsExt},
};

fn fd(f: &File) -> PathBuf {
    format!("/proc/self/fd/{}", f.as_raw_fd()).into()
}
fn directory(p: &Path) -> std::io::Result<File> {
    File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(p)
}

fn root(path: &Path) -> Result<File> {
    ensure!(path.is_absolute(), "use an absolute AMD_AGENT_HOME");
    let mut at = directory(Path::new("/"))?;
    for part in path.components() {
        match part {
            std::path::Component::RootDir => continue,
            std::path::Component::Normal(name) => at = directory(&fd(&at).join(name))?,
            _ => bail!("unsupported storage path"),
        }
    }
    Ok(at)
}

fn digest_name(name: &str) -> bool {
    name.len() == 64
        && name
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn attachments(session: &File) -> Result<HashSet<String>> {
    use rusqlite::{Connection, OpenFlags};
    let path = fd(session).join("history.sqlite");
    let db = artifact::open(&path)?;
    ensure!(db.metadata()?.is_file(), "missing history");
    // Omit uncheckpointed rows rather than create SHM during an inventory.
    let con = Connection::open_with_flags(
        format!("file:{}?immutable=1", fd(&db).display()),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )?;
    let mut query = con.prepare("select data from events where kind='attach'")?;
    let mut ids = HashSet::new();
    for row in query.query_map([], |r| r.get::<_, String>(0))? {
        let v: Value = serde_json::from_str(&row?)?;
        for key in ["id", "text"] {
            if let Some(id) = v[key].as_str() {
                ids.insert(id.to_owned());
            }
        }
    }
    Ok(ids)
}

struct Inventory {
    seen: HashSet<(u64, u64)>,
    items: Vec<Value>,
    warnings: Vec<String>,
    apply: bool,
}

impl Inventory {
    fn record(&mut self, path: &Path, m: &Metadata, kind: &str, reason: &str) {
        if !self.seen.insert((m.dev(), m.ino())) {
            return;
        }
        let allocated = m.blocks() * 512;
        self.items
            .push(json!({"path":path.to_string_lossy(),"kind":kind,
            "owner_uid":m.uid(),"bytes":m.len(),"allocated_bytes":allocated,
            "use":reason,"reclaimable_bytes":if reason=="inactive" {allocated} else {0},
            "removed_bytes":if reason=="removed"{allocated}else{0}}));
    }

    fn session(&mut self, path: &Path, dir: &File) -> Result<()> {
        let root = fd(dir);
        let writer = artifact::open(&root.join("writer"))
            .ok()
            .filter(|w| w.metadata().is_ok_and(|m| m.is_file()) && w.try_lock().is_ok());
        let readers = directory(&root.join("objects"))
            .ok()
            .filter(|d| d.try_lock().is_ok());
        let idle = writer.is_some() && readers.is_some();
        let docs = attachments(dir).unwrap_or_else(|_| {
            self.warnings.push(format!(
                "{}: attachments unknown, objects protected",
                path.display()
            ));
            HashSet::new()
        });
        for sub in ["", "objects", "read-cache"] {
            let parent = if sub.is_empty() {
                dir.try_clone()?
            } else {
                match directory(&root.join(sub)) {
                    Ok(d) => d,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(e) => {
                        self.warnings
                            .push(format!("{}: {e}", path.join(sub).display()));
                        continue;
                    }
                }
            };
            for entry in fs::read_dir(fd(&parent))? {
                let entry = entry?;
                let name = entry.file_name();
                let full = path.join(sub).join(&name);
                let name = name.to_string_lossy();
                let p = entry.path();
                let m = fs::symlink_metadata(&p)?;
                if m.is_dir() {
                    continue;
                }
                let mut kind = match (sub, name.as_ref()) {
                    ("", "native.ckpt") => "persistent_snapshot",
                    ("", "native.ckpt.1" | "native.ckpt.2" | "native.ckpt.3" | "native.ckpt.4") => {
                        "persistent_snapshot"
                    }
                    ("objects", id) if docs.contains(id) => "attachment",
                    ("read-cache", _) => "cache",
                    ("", "cancel" | "history.sqlite-wal" | "history.sqlite-shm") => "transient",
                    ("", copy) if session::schema::is_copy(copy) => "backup",
                    _ => "session",
                };
                let part = name.starts_with(".amd-part-");
                if part {
                    kind = "transient";
                }
                let partial_kind = part.then(|| format!("partial:{name}"));
                let candidate = part || (sub == "read-cache" && digest_name(&name));
                let reason = if !m.is_file() {
                    "link_or_special"
                } else if !candidate {
                    "protected"
                } else if !idle {
                    "busy_or_missing_lease"
                } else if self.seen.contains(&(m.dev(), m.ino())) {
                    "duplicate"
                } else {
                    inspect(
                        &p,
                        &m,
                        partial_kind.as_deref().unwrap_or("memo"),
                        (!part).then_some(&name),
                        self.apply,
                    )
                    .unwrap_or("unavailable")
                };
                self.record(&full, &m, kind, reason);
            }
        }
        Ok(())
    }

    fn sessions(&mut self, home: &Path) -> Result<()> {
        if !home.try_exists()? {
            return Ok(());
        }
        let base = root(home)?;
        for entry in fs::read_dir(fd(&base))? {
            let entry = entry?;
            if !digest_name(&entry.file_name().to_string_lossy()) {
                continue;
            }
            let Ok(project) = directory(&entry.path()) else {
                self.warnings
                    .push("skipped inaccessible project or link".into());
                continue;
            };
            for child in fs::read_dir(fd(&project))? {
                let child = child?;
                let name = child.file_name();
                if session::name(&name.to_string_lossy()).is_err() {
                    continue;
                }
                let path = home.join(entry.file_name()).join(name);
                let result = directory(&child.path())
                    .map_err(anyhow::Error::from)
                    .and_then(|d| self.session(&path, &d));
                if let Err(e) = result {
                    self.warnings.push(format!("{}: {e}", path.display()));
                }
            }
        }
        Ok(())
    }
}

fn inspect(
    p: &Path,
    m: &Metadata,
    kind: &str,
    id: Option<&str>,
    apply: bool,
) -> Result<&'static str> {
    let f = artifact::open(p)?;
    let actual = f.metadata()?;
    if (m.dev(), m.ino()) != (actual.dev(), actual.ino()) || !artifact::owned(&f, kind) {
        return Ok("foreign_or_linked");
    }
    if !f.try_lock().is_ok() || !artifact::exclusive(&f) {
        return Ok("active_or_uncertain");
    }
    if let Some(id) = id {
        let mut bytes = Vec::new();
        (&f).take(4 << 20).read_to_end(&mut bytes)?;
        if actual.len() != bytes.len() as u64 || hash(&bytes) != id {
            return Ok("modified");
        }
    }
    if !apply {
        return Ok("inactive");
    }
    if !artifact::same(&f, p) || !artifact::owned(&f, kind) || !artifact::leased(&f) {
        return Ok("identity_changed");
    }
    fs::remove_file(p)?;
    Ok("removed")
}

/// Called after acquiring the session writer. Only report recognized
/// fragments. Cleanup requires a separate explicit request.
pub(crate) fn interrupted(path: &Path) -> bool {
    let Ok(base) = root(path) else { return false };
    ["", "objects", "read-cache"].into_iter().any(|sub| {
        let Ok(parent) = directory(&fd(&base).join(sub)) else {
            return false;
        };
        let Ok(mut entries) = fs::read_dir(fd(&parent)) else {
            return false;
        };
        entries.any(|e| {
            let Ok(entry) = e else { return false };
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with(".amd-part-")
                && artifact::open(&entry.path()).is_ok_and(|f| artifact::partial(&f, &name))
        })
    })
}

/// What a person asks about, unlike `kind`, which names the rule that protects a file.
fn category(item: &Value) -> &'static str {
    let path = Path::new(item["path"].as_str().unwrap_or_default());
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match item["kind"].as_str().unwrap_or_default() {
        "external_weights" | "required_table" => "weights",
        "attachment" => "attachments",
        "cache" => "read_cache",
        "backup" => "copies",
        "persistent_snapshot" => "native_snapshot",
        _ if name.starts_with("history.sqlite") => "history",
        "session" if path.parent().is_some_and(|p| p.ends_with("objects")) => "objects",
        _ => "other",
    }
}

/// Files, bytes, disk blocks, and how many of those blocks stay or can go. What was just removed is gone.
fn categories(items: &[Value]) -> Value {
    let mut out = std::collections::BTreeMap::<&str, [u64; 4]>::new();
    for item in items {
        let n = |key: &str| item[key].as_u64().unwrap_or_default();
        if n("removed_bytes") > 0 {
            continue;
        }
        let row = out.entry(category(item)).or_default();
        for (sum, value) in
            row.iter_mut()
                .zip([1, n("bytes"), n("allocated_bytes"), n("reclaimable_bytes")])
        {
            *sum += value;
        }
    }
    out.into_iter()
        .map(|(name, [files, bytes, allocated, reclaimable])| {
            let row = json!({"files":files,"bytes":bytes,"allocated_bytes":allocated,
                "reclaimable_bytes":reclaimable,"protected_bytes":allocated-reclaimable});
            (name.to_owned(), row)
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

pub fn inventory(external: Vec<(PathBuf, &'static str)>, apply: bool) -> Result<Value> {
    let mut inv = Inventory {
        seen: Default::default(),
        items: vec![],
        warnings: vec![],
        apply,
    };
    for (p, kind) in external {
        match p.metadata() {
            Ok(m) if m.is_file() => inv.record(&p, &m, kind, "external"),
            _ => inv.warnings.push(format!("missing {}", p.display())),
        }
    }
    let home = std::env::var_os("AMD_AGENT_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state/amd-engine"))
        })
        .context("no session home")?;
    inv.sessions(&home)?;
    inv.items
        .sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    let sum = |k: &str| inv.items.iter().filter_map(|v| v[k].as_u64()).sum::<u64>();
    let categories = categories(&inv.items);
    let session = |k: &str| {
        let rows = categories.as_object().into_iter().flatten();
        rows.filter(|(name, _)| *name != "weights")
            .filter_map(|(_, row)| row[k].as_u64())
            .sum::<u64>()
    };
    Ok(
        json!({"schema":1,"applied":apply,"file_bytes":sum("bytes"),"ram_bytes":null,"vram_bytes":null,
        "reclaimable_bytes":sum("reclaimable_bytes"),"removed_bytes":sum("removed_bytes"),
        "sessions_in":home,"session_allocated_bytes":session("allocated_bytes"),
        "session_protected_bytes":session("protected_bytes"),"categories":categories,
        "items":inv.items,"warnings":inv.warnings}),
    )
}
