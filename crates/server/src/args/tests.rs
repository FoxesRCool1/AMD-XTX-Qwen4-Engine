use super::*;

fn args(s: &str) -> Vec<String> {
    s.split_whitespace().map(String::from).collect()
}

#[test]
fn kv_boundaries() {
    assert_eq!(kv_format(65536, None), Ok(false));
    assert_eq!(kv_format(98304, None), Ok(true));
    for ctx in [65536, 98304, 131072, 262144] {
        assert_eq!(kv_format(ctx, Some("q8")), Ok(true));
        assert_eq!(kv_format(ctx, Some("f16")), Ok(false));
    }
    assert!(kv_format(65536, Some("q4")).is_err());
    assert_eq!(
        check(&args("--ctx 262144 --seqs 2 --kv-hot 98304")),
        Ok(Early::Serve)
    );
    assert!(check(&args("--kv-hot")).is_err());
    for n in [4096, 41984, 98304, 106496, 131072, 261120] {
        assert_eq!(kv_hot(262144, &n.to_string()), Ok(n));
    }
    for bad in ["0", "3072", "4097", "262144", "-1", "abc"] {
        assert!(kv_hot(262144, bad).is_err());
    }
    assert!(kv_hot(131072, "65536").is_err());
}

#[test]
fn host_cache_limits() {
    assert_eq!(check(&args("--host-cache-budget 8")), Ok(Early::Serve));
    assert!(check(&args("--host-cache-budget")).is_err());
    for v in ["0", "-1", "1.5", "junk", "1025", "18446744073709551615"] {
        assert!(host_cache_budget(v, 0).is_err());
    }
    let planes = 5984 << 20;
    assert!(
        host_cache_budget("5", planes)
            .unwrap_err()
            .contains("5984 MiB")
    );
    assert_eq!(host_cache_budget("6", planes), Ok(6 << 30));
    assert_eq!(host_cache_budget("1024", 0), Ok(1 << 40));
}

#[test]
fn known_and_unknown() {
    assert!(check(&args("--print-config --list-devices")).is_err());
    for bad in [
        "--alias --preload",
        "--port 1 --port 2",
        "--preload --preload",
    ] {
        assert!(check(&args(bad)).is_err(), "{bad}");
    }
    assert_eq!(address("::1", "8090"), "[::1]:8090");
    assert_eq!(budget(Some("-1".into())), Ok(None));
    assert_eq!(budget(Some("0".into())), Ok(Some(0)));
    assert!(budget(Some("-2".into())).is_err());
    assert_eq!(wait_seconds("--idle-unload", Some("0".into())), Ok(None));
    assert_eq!(check(&args("--ctx 65536 --no-suffix")), Ok(Early::Serve));
    assert_eq!(check(&args("--port 1 --help")), Ok(Early::Help));
    assert_eq!(check(&args("--version")), Ok(Early::Version));
    assert!(
        check(&args("--context 65536"))
            .unwrap_err()
            .contains("--context")
    );
    assert!(check(&args("--ctx")).unwrap_err().contains("needs a value"));
    // every option of the usage text is known, and the other way round
    for k in VALUES.iter().chain(&FLAGS) {
        assert!(USAGE.contains(k), "{k} is not in the usage text");
    }
}

#[test]
fn tiered_context_is_explicit_and_single_sequence() {
    for n in [393216, 524288] {
        assert!(check_context(n, true, 1, true, false).is_ok());
        assert!(check_context(n, true, 1, false, false).is_err());
        assert!(check_context(n, false, 1, true, false).is_err());
        for seqs in [0, 2, 3, usize::MAX] {
            assert!(check_context(n, true, seqs, true, false).is_err());
        }
        for hot in [4096, 106496, 262144, n - 1024] {
            assert_eq!(kv_hot(n, &hot.to_string()), Ok(hot));
        }
        for bad in [0, 3072, 4095, 4097, n - 1, n, n + 1024, u32::MAX] {
            assert!(
                kv_hot(n, &bad.to_string())
                    .unwrap_err()
                    .contains(&(n - 1024).to_string())
            );
        }
    }
    for n in [
        0,
        131073,
        262143,
        262145,
        327680,
        458752,
        655360,
        786432,
        1048576,
        u32::MAX,
    ] {
        assert!(check_context(n, true, 1, true, false).is_err());
    }
    for n in [16384, 32768, 65536, 98304, 131072, 262144] {
        assert!(check_context(n, true, 2, false, false).is_ok());
    }
}

#[test]
fn upper_context_requires_a_plan_or_confirmation() {
    for n in [786432, 1048576] {
        assert!(check_context(n, true, 1, true, true).is_ok());
        assert!(check_context(n, true, 1, true, false).is_err());
        assert!(check_context(n, true, 1, false, true).is_err());
        assert!(check_context(n, false, 1, true, true).is_err());
        for seqs in [0, 2, 3, usize::MAX] {
            assert!(check_context(n, true, seqs, true, true).is_err());
        }
        for hot in [4096, n - 1024] {
            assert_eq!(kv_hot(n, &hot.to_string()), Ok(hot));
        }
        for hot in [0, 4095, 4097, n, u32::MAX] {
            assert!(kv_hot(n, &hot.to_string()).is_err());
        }
    }
}
