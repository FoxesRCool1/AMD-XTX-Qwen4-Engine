use super::*;
#[test]
fn only_a_complete_load_commits_the_automatic_count() {
    let mut placement = Placement::default();
    placement.configure(true, None, None, None).unwrap();
    let setup = |count| Setup {
        hot: 0,
        chunk: Some(1024),
        batch: Some(1024),
        cache: Some(0),
        park: 0,
        plan: Some((count, json!({"layers": [0,1]}))),
    };
    drop(setup(20));
    assert_eq!(placement.committed.get(), None);
    let report = placement.report.as_ref().unwrap();
    assert!(report.lock().unwrap().is_null());
    setup(2).commit(&placement);
    assert_eq!(placement.committed.get(), Some(&2));
    assert_eq!(report.lock().unwrap()["layers"], json!([0, 1]));
}

#[test]
fn explicit_zero_conflicts_and_mib_cannot_wrap() {
    let config = |auto, n: Option<&str>, cap: Option<&str>| {
        Placement::default().configure(auto, n.map(str::to_owned), cap.map(str::to_owned), None)
    };
    assert_eq!(config(false, None, None), Ok(0));
    for n in 0..=40 {
        assert_eq!(config(false, Some(&n.to_string()), None), Ok(n));
        assert!(config(true, Some(&n.to_string()), None).is_err());
    }
    for n in ["41", "-1", "no", "0.1"] {
        assert!(config(false, Some(n), None).is_err());
    }
    for cap in ["0", "-1", "", "17592186044416", "18446744073709551615"] {
        assert!(config(true, None, Some(cap)).is_err());
    }
    assert!(config(true, None, Some("17592186044415")).is_ok());
}
