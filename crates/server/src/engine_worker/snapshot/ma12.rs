//! Exercise the real checkpoint reader before the decoder reserves a host buffer.
use super::{file, fingerprint};
use std::fs;

fn with_checkpoint(run: impl FnOnce(&std::path::Path, [u8; 32], &[u32])) {
    let dir = std::env::temp_dir().join(format!(
        "ma12-{}-{}",
        std::process::id(),
        std::thread::current()
            .name()
            .unwrap()
            .rsplit(':')
            .next()
            .unwrap()
    ));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("native.ckpt");
    let ids = [8, 2, 4, 9];
    let key = fingerprint(b"weights A", 1).unwrap();
    file::save(&path, &key, &ids[..3], b"GDN+KV").unwrap();
    let mut dst = [0; 6];
    assert!(
        file::Source::open(&path, &key, &ids, 131072, |_| Some(6))
            .unwrap()
            .verify(&mut dst)
    );
    assert_eq!(&dst, b"GDN+KV");
    run(&path, key, &ids);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn m28_same_tokens_distinct_weights() {
    with_checkpoint(|path, _, ids| {
        let other = fingerprint(b"weights B", 1).unwrap();
        assert!(matches!(
            file::Source::open(path, &other, ids, 131072, |_| panic!(
                "unexpected layout lookup"
            )),
            Err("incompatible")
        ));
    });
}

#[test]
fn m29_missing_or_stale_recurrent_state() {
    with_checkpoint(|path, key, ids| {
        let mut bytes = fs::read(path).unwrap();
        let start = bytes.len() - 32 - 6;
        bytes[start] ^= 1;
        fs::write(path, &bytes).unwrap();
        let open = || file::Source::open(path, &key, ids, 131072, |_| Some(6));
        assert!(!open().is_ok_and(|s| s.verify(&mut [0; 6])));
        bytes.drain(start..start + 4);
        fs::write(path, bytes).unwrap();
        assert!(matches!(open(), Err("invalid_size")));
    });
}

#[test]
fn m30_bad_checksum_rejected_before_staging() {
    with_checkpoint(|path, key, ids| {
        let mut bytes = fs::read(path).unwrap();
        let open = || file::Source::open(path, &key, ids, 131072, |_| Some(6));
        let already_open = open().unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(path, bytes).unwrap();
        assert!(!already_open.verify(&mut [0; 6]));
        assert!(
            open().is_err(),
            "corrupt checkpoint reached decoder allocation boundary"
        );
    });
}

#[test]
fn m30_checks_across_chunks_and_rechecks_at_import() {
    with_checkpoint(|path, key, ids| {
        let data = vec![3; 2 * 65536 + 1];
        file::save(path, &key, &ids[..3], &data).unwrap();
        let open = || file::Source::open(path, &key, ids, 131072, |_| Some(data.len() as u64));
        let mut dst = vec![0; data.len()];
        assert!(open().unwrap().verify(&mut dst));
        assert_eq!(dst, data);
        let source = open().unwrap();
        let mut bytes = fs::read(path).unwrap();
        let last = bytes.len() - 33;
        bytes[last] ^= 1;
        fs::write(path, bytes).unwrap();
        assert!(!source.verify(&mut dst));
        assert!(matches!(open(), Err("invalid_payload")));
    });
}

#[test]
fn parent_digest_depth_boundary_and_engine_bind_each_delta() {
    let mut h = super::Head {
        depth: 0,
        digest: [42; 32],
        ids: vec![0; 100],
        ends: vec![100],
    };
    let key = h.child_key([1; 32]);
    assert_ne!(key, h.child_key([0; 32]));
    h.digest[31] ^= 1;
    assert_ne!(key, h.child_key([1; 32]));
    h.digest[31] ^= 1;
    h.depth = 1;
    assert_ne!(key, h.child_key([1; 32]));
    h.depth = 0;
    h.ids.push(0);
    assert_ne!(key, h.child_key([1; 32]));
}
