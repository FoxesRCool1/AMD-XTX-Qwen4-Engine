//! Local diagnostics only. Never put process information in an HTTP response,
//! a saved turn, a task pipe or model input.
use std::{collections::BTreeMap, fs, os::unix::fs::MetadataExt, path::Path};

fn client(info: &str) -> Option<(&str, u64, u64)> {
    let field = |key: &str| {
        info.lines()
            .find_map(|line| line.strip_prefix(key).map(str::trim))
    };
    if field("drm-driver:")? != "amdgpu" {
        return None;
    }
    let device = field("drm-pdev:")?;
    let id = field("drm-client-id:")?.parse().ok()?;
    let mut value = field("drm-resident-vram:")
        .or_else(|| field("drm-memory-vram:"))?
        .split_whitespace();
    let n: u64 = value.next()?.parse().ok()?;
    let bytes = n.checked_mul(match value.next()? {
        "B" => 1,
        "KiB" => 1024,
        "MiB" => 1 << 20,
        "GiB" => 1 << 30,
        _ => return None,
    })?;
    Some((device, id, bytes))
}

fn usage(dir: &Path) -> BTreeMap<String, u64> {
    let mut devices = BTreeMap::<String, u64>::new();
    let Ok(fds) = fs::read_dir(dir.join("fd")) else {
        return devices;
    };
    let mut seen = std::collections::HashSet::new();
    for fd in fds.flatten() {
        if !fs::read_link(fd.path()).is_ok_and(|target| target.starts_with("/dev/dri")) {
            continue;
        }
        let Ok(info) = fs::read_to_string(dir.join("fdinfo").join(fd.file_name())) else {
            continue;
        };
        if let Some((device, id, bytes)) = client(&info)
            && seen.insert((device.to_owned(), id))
        {
            let total = devices.entry(device.to_owned()).or_default();
            *total = total.saturating_add(bytes);
        }
    }
    devices
}

pub(crate) fn owners(error: &anyhow::Error) -> Option<String> {
    if !error
        .chain()
        .any(|e| e.to_string().contains("cannot load: heap Device"))
    {
        return None;
    }
    let uid = unsafe { libc::geteuid() };
    let mut rows = vec![];
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            if !entry.metadata().is_ok_and(|meta| meta.uid() == uid) {
                continue;
            }
            let dir = entry.path();
            for (device, bytes) in usage(&dir) {
                let mib = bytes >> 20;
                if mib < 256 {
                    continue;
                }
                let Ok(exe) = fs::read_link(dir.join("exe")) else {
                    continue;
                };
                let name: String = exe
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .chars()
                    .take(64)
                    .map(|c| if c.is_ascii_graphic() { c } else { '?' })
                    .collect();
                let action = match name.as_str() {
                    "crimson-server" | "amd-engine-server" => "POST /unload on that server if idle",
                    "crimson" | "amd-engine" => {
                        "/sleep in that chat if using a private native worker"
                    }
                    _ => "release memory in that application",
                };
                rows.push((
                    mib,
                    format!("{name} PID {pid} · {mib} MiB on {device} · {action}"),
                ));
            }
        }
    }
    rows.sort_unstable_by(|a, b| b.cmp(a));
    let mut message = String::from(
        "Local AMD VRAM by process (same user, largest visible allocations, shared buffers may overlap)",
    );
    if rows.is_empty() {
        message.push_str("\nNo large allocation visible. Check other users or workers.")
    }
    for (_, row) in rows.into_iter().take(5) {
        message.push('\n');
        message.push_str(&row);
    }
    Some(message)
}

#[test]
fn prefer_resident_bytes_and_require_a_known_unit() {
    let info =
        "drm-driver: amdgpu\ndrm-pdev: 0000:01:00.0\ndrm-client-id: 7\ndrm-memory-vram: 3 MiB\n";
    assert_eq!(client(info), Some(("0000:01:00.0", 7, 3 << 20)));
    assert_eq!(
        client(&format!("{info}drm-resident-vram: 512 KiB")),
        Some(("0000:01:00.0", 7, 512 << 10))
    );
    assert!(client(&info.replace("MiB", "unknown")).is_none());
}
