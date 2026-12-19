use super::eligible;

#[test]
fn sparse_decode_matches_complete_model_names() {
    for name in [
        "AMD Radeon RX 7900 XTX (RADV NAVI31)",
        "AMD Radeon RX 7900 XT (RADV NAVI31)",
        "RX 7900 XT",
        "AMD Radeon RX 7900 XTX  ",
    ] {
        assert!(eligible(name), "{name}");
    }
    for name in [
        "AMD Radeon RX 7800 XT (RADV NAVI32)",
        "AMD Radeon RX 7900 GRE (RADV NAVI31)",
        "AMD Radeon RX 7900 XTXM",
        "RX 7900 XT Mobile",
        "AMD Radeon Pro W7900 (RADV NAVI31)",
        "Other (RX 7900 XT)",
        "NOTRX 7900 XT",
        "",
    ] {
        assert!(!eligible(name), "{name}");
    }
}
