use super::*;

impl Decoder<'_> {
    /// Puts `set` in place of the host blocks and gives back the old ones. Every cache gets its
    /// block's address; the recorded command buffers still hold the old ones, so
    /// [`Decoder::rerecord_all`] has to follow.
    pub(in crate::decode) fn hosts_swap(&mut self, set: Vec<Buffer>) -> Vec<Buffer> {
        assert_eq!(
            set.len(),
            self.hosts.len(),
            "host blocks of another decoder"
        );
        let old = std::mem::replace(&mut self.hosts, set);
        let mut at = self.hosts.iter().map(|b| b.addr);
        for l in &mut self.layers {
            if let Mixer::Attn(_, c) = &mut l.mixer {
                c.host = at.next().unwrap();
            }
        }
        self.mtp.cache.host = at.next().unwrap();
        assert!(at.next().is_none());
        old
    }

    /// Bytes of the spare host blocks: a set that a parked sequence left behind when it came back,
    /// kept for the next sequence that is handed over.
    pub fn host_spare_bytes(&self) -> u64 {
        self.host_spare.iter().map(|b| b.size).sum()
    }

    /// Releases the spare host blocks.
    pub fn host_spare_drop(&mut self) {
        for b in std::mem::take(&mut self.host_spare) {
            self.free_cache(b);
        }
    }
}
