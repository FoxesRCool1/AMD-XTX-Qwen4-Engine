use super::{PathBuf, read};

/// Supervised measurements bind every sample to the verified Vulkan PCI address.
/// Keep the historical largest-AMD-card default for unselected runs.
pub fn card() -> Option<PathBuf> {
    let pci = std::env::var_os("AMD_ENGINE_BENCH_PCI");
    let cards = std::fs::read_dir("/sys/class/drm")
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path().join("device"))
        .filter(|d| read(d.join("vendor")).as_deref() == Some("0x1002"))
        .filter_map(|d| d.canonicalize().ok());
    select_card(cards, pci.as_deref())
}

fn select_card(
    mut cards: impl Iterator<Item = PathBuf>,
    pci: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    if let Some(id) = pci {
        return cards.find(|d| d.file_name() == Some(id));
    }
    let vram = |d: &PathBuf| {
        read(d.join("mem_info_vram_total"))
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0)
    };
    cards.max_by_key(|d| (vram(d), std::cmp::Reverse(d.clone())))
}

#[test]
fn explicit_pci_never_falls_back_to_another_card() {
    let cards = || {
        ["0000:01:00.0", "0000:0a:00.0"]
            .into_iter()
            .map(PathBuf::from)
    };
    assert_eq!(
        select_card(cards(), Some("0000:0a:00.0".as_ref())),
        cards().nth(1)
    );
    assert!(select_card(cards(), Some("0000:02:00.0".as_ref())).is_none());
}
