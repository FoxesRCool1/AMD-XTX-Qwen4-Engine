//! Request-local checkpoint reservations for expert prefill batches.
use super::*;

/// The checkpoint that makes room for one at `len` when the slots are full.
pub(super) fn replaced(dec: &Decoder, len: usize, keep: &[usize]) -> Option<u32> {
    let l = dec.checkpoints();
    if l.len() < CKPT_SLOTS || l.contains(&(len as u32)) {
        return None;
    }
    shelf::checkpoint_victim(&l, |p| keep.contains(&(p as usize))).map(|i| l[i])
}

/// [`checkpoint`] for a position inside the expert batch that is decoded next
/// ([`Decoder::checkpoint_ahead`]).
pub(in crate::spec) fn checkpoint_ahead(
    dec: &mut Decoder,
    st: &mut Stats,
    len: usize,
    mtp: bool,
    keep: &[usize],
) -> Result<()> {
    if let Some(l) = replaced(dec, len, keep) {
        dec.checkpoint_drop(l);
    }
    if allow_host_refusal(dec.checkpoint_ahead(len as u32, mtp))?.is_some() {
        st.ckpts += 1;
    }
    Ok(())
}
