use super::*;

pub(super) const SPLIT_POSITIONS: u64 = 8;
pub(super) const SPLIT_DEPTH: usize = 2;

// A split inherits the last solo window even after flush(). Each branch
// needs n - 1 catch-up positions plus room for a full draft_pair call.
pub(super) fn check_split_source(src: HSrc) -> Result<()> {
    if let HSrc::Win { n, .. } = src
        && u64::from(n) + SPLIT_DEPTH as u64 > SPLIT_POSITIONS + 1
    {
        return Err(gpu::Error::Missing(
            "split windows: last window exceeds paired MTP position capacity".into(),
        ));
    }
    Ok(())
}

#[test]
fn split_reserves_both_branches_before_copying_a_wide_window() {
    assert!(check_split_source(HSrc::Plain { next: 12 }).is_ok());
    for n in 1..=MAX_VERIFY_COLS as u32 {
        assert_eq!(check_split_source(HSrc::Win { pos0: 0, n }).is_ok(), n <= 7);
    }
}
