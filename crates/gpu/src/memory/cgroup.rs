//! Extra system RAM bound for opt-in placement. The default allocator and
//! previously supported shared-memory path keep their existing budgets.

#[cfg(any(target_os = "linux", test))]
use std::path::Path;

pub fn placement_ram() -> Option<u64> {
    let available = super::available_ram()?;
    #[cfg(target_os = "linux")]
    {
        let groups = std::fs::read_to_string("/proc/self/cgroup").ok()?;
        let root = Path::new("/sys/fs/cgroup");
        if let Some(path) = groups.lines().find_map(|s| s.strip_prefix("0::/")) {
            return bounded(
                available,
                root,
                Path::new(path),
                |file| match std::fs::read_to_string(file) {
                    Ok(s) => Some(s),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                    Err(_) => Some(String::new()),
                },
            );
        }
    }
    Some(available)
}

#[cfg(any(target_os = "linux", test))]
fn bounded(
    mut available: u64,
    root: &Path,
    path: &Path,
    read: impl Fn(&Path) -> Option<String>,
) -> Option<u64> {
    // A container can expose only the root of its own cgroup namespace.
    let path = if path
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        path
    } else {
        Path::new("")
    };
    for part in path.ancestors() {
        let dir = root.join(part);
        let mut limit = None;
        for file in ["memory.max", "memory.high"] {
            if let Some(v) = read(&dir.join(file))
                && v.trim() != "max"
            {
                let bytes = v.trim().parse::<u64>().ok()?;
                limit = Some(limit.unwrap_or(u64::MAX).min(bytes));
            }
        }
        if let Some(limit) = limit {
            let used = read(&dir.join("memory.current"))?
                .trim()
                .parse::<u64>()
                .ok()?;
            available = available.min(limit.saturating_sub(used));
        }
    }
    Some(available)
}

#[test]
fn respect_nested_memory_limits() {
    let check = |used: &str, parent: &str| {
        bounded(100, Path::new("/cg"), Path::new("a/b"), |p| {
            Some(
                match p.to_str()? {
                    "/cg/a/b/memory.high" => "80",
                    "/cg/a/b/memory.max" => "max",
                    "/cg/a/b/memory.current" => used,
                    "/cg/a/memory.max" => parent,
                    "/cg/a/memory.current" => "20",
                    _ => return None,
                }
                .into(),
            )
        })
    };
    assert_eq!(check("10", "max"), Some(70));
    assert_eq!(check("10", "45"), Some(25));
    assert_eq!(check("99", "100"), Some(0));
    assert_eq!(check("bad", "100"), None);
    assert_eq!(
        bounded(100, Path::new("/cg"), Path::new(""), |_| None),
        Some(100)
    );
}
