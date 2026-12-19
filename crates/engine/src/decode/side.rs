//! An exclusive, reversible view of one physical decoder. All writes use the
//! original recorded addresses. Before a writer runs, shadow just the ring
//! cells it can overwrite (including their wrap aliases) and the pooled keys.
//! Both images and the two recurrent states are released at the last fence.
use super::*;

const PAGE: u32 = 256;
const RESERVE: u64 = 256 << 20;
const MAX: u32 = 4096;

#[derive(Clone, Copy)]
struct State {
    src: HSrc,
    mtp: u32,
    first: Option<u32>,
    tier: [tier::Tier; 2],
}

impl State {
    fn read(d: &Decoder) -> Self {
        Self {
            src: d.h_src,
            mtp: d.mtp_pos,
            first: d.step_first,
            tier: d.tier,
        }
    }

    fn install(self, d: &mut Decoder, at: u32) {
        d.h_src = self.src;
        d.mtp_pos = self.mtp;
        d.step_first = self.first;
        d.tier = self.tier;
        // The mirror above the fork may belong to the other writer. All
        // private cells are younger than a ring and resident on the card.
        for t in &mut d.tier {
            t.invalidate_after(at);
        }
        d.commit = 0;
        d.awaiting = 0;
    }
}

pub struct SideLease<'g> {
    gpu: &'g Gpu,
    at: u32,
    states: crate::pending::Pending<Buffer, Box<dyn FnOnce(Buffer) + 'g>>,
    pages: Vec<Buffer>,
    main: State,
    side: Option<State>,
    slots: Vec<Slot>,
    short: Option<Shortlist>,
    active: bool,
    pub copied: u64,
}

impl Drop for SideLease<'_> {
    fn drop(&mut self) {
        for page in self.pages.drain(..) {
            self.gpu.free(page);
        }
        // Every transfer and kernel submission on this path is synchronous.
        // states is freed by its owner below.
    }
}

fn spans(c: AttnCache, start: u32, n: u32) -> Vec<(u64, u64)> {
    let mut parts = Vec::with_capacity(5);
    let cell = AttnCache::cell_bytes(c.q8);
    let pos = start % c.hot;
    let first = n.min(c.hot - pos);
    for base in [c.k(), c.v()] {
        parts.push((base + u64::from(pos) * cell, u64::from(first) * cell));
        if n > first {
            parts.push((base, u64::from(n - first) * cell));
        }
    }
    parts.push((
        c.pooled() + u64::from(start / 4) * 256,
        u64::from(n / 4) * 256,
    ));
    parts
}

fn capacity(need: u32) -> Option<u32> {
    (need <= MAX).then(|| need.max(512).next_multiple_of(PAGE))
}

impl<'g> Decoder<'g> {
    fn side_page_bytes(&self) -> u64 {
        (2 * AttnCache::cell_bytes(self.kv_q8) + 64)
            * u64::from(PAGE)
            * self.caches.len() as u64
            * 2
    }

    /// Maximum private growth, including the unaligned fork's partial
    /// pooled key. Both images of each page share one allocation.
    pub fn side_headroom(&self) -> u64 {
        2 * self.checkpoint_bytes() + self.side_page_bytes() * u64::from((MAX + 3).div_ceil(PAGE))
    }

    #[cfg(feature = "probe4")]
    pub(crate) fn group_budget(&self, at: u32, through: u32) -> Result<()> {
        let n = capacity(through.saturating_sub(at))
            .ok_or_else(|| gpu::Error::Missing("side span".into()))?;
        let bytes = self.checkpoint_bytes() * 2
            + self.side_page_bytes() * u64::from((n + at % 4).div_ceil(PAGE));
        if bytes >= 200 << 20 || through > self.ctx {
            return Err(gpu::Error::Missing("group over budget".into()));
        }
        self.gpu.check_budget(Heap::Device, bytes, RESERVE)
    }

    pub(crate) fn side_lease(&self, at: u32) -> Result<SideLease<'g>> {
        let size = self.checkpoint_bytes() * 2;
        self.gpu.check_budget(Heap::Device, size, RESERVE)?;
        let gpu = self.gpu;
        let free: Box<dyn FnOnce(Buffer) + 'g> = Box::new(move |buf| gpu.free(buf));
        let states = crate::pending::Pending::new(gpu.buffer(Heap::Device, size)?, free);
        Ok(SideLease {
            gpu: self.gpu,
            at,
            states,
            pages: vec![],
            main: State::read(self),
            side: None,
            slots: vec![],
            short: None,
            active: false,
            copied: 0,
        })
    }
}

impl SideLease<'_> {
    fn base(&self) -> u32 {
        self.at / 4 * 4
    }

    pub fn reserve(&mut self, d: &Decoder, through: u32) -> Result<bool> {
        self.reserve_with_headroom(d, through, RESERVE)
    }

    /// Ask for additional free device memory after this reservation.
    /// The caller can only raise the minimum headroom for the lease.
    pub fn reserve_with_headroom(
        &mut self,
        d: &Decoder,
        through: u32,
        keep_free: u64,
    ) -> Result<bool> {
        let Some(n) = capacity(through.saturating_sub(self.at)) else {
            return Ok(false);
        };
        let count = (n + self.at - self.base()).div_ceil(PAGE) as usize;
        let size = d.side_page_bytes();
        while self.pages.len() < count {
            self.gpu
                .check_budget(Heap::Device, size, RESERVE.max(keep_free))?;
            let b = self.gpu.buffer(Heap::Device, size)?;
            self.pages.push(b);
        }
        Ok(true)
    }

    // Each page contains the two writers' images. Bytes below a partial
    // pooled key are shared and never visible as another branch's suffix.
    fn transfer(&mut self, d: &Decoder, side: bool, save: bool, count: usize) -> Result<()> {
        let mut bytes = 0;
        self.gpu.once(|r| {
            let mut copy = |buf: &Buffer, off: u64, storage: &Buffer, dst: u64, n: u64| {
                if save {
                    r.copy(buf, off, storage, dst, n);
                } else {
                    r.copy(storage, dst, buf, off, n);
                }
                bytes += n;
            };
            let mut offset = u64::from(side) * self.states.size / 2;
            for (b, off, n) in d.ckpt_parts() {
                copy(b, off, &self.states, offset, n);
                offset += n;
            }
            for (i, page) in self.pages.iter().take(count).enumerate() {
                let start = self.base() + i as u32 * PAGE;
                if start >= d.ctx {
                    break;
                }
                let parts = spans(d.cache_layout(), start, PAGE.min(d.ctx - start));
                let mut pos = u64::from(side) * page.size / 2;
                for cache in &d.caches {
                    for &(off, n) in &parts {
                        copy(cache, off, page, pos, n);
                        pos += n;
                    }
                }
            }
        })?;
        self.copied += bytes;
        Ok(())
    }

    pub fn enter(
        &mut self,
        d: &mut Decoder,
        end: (u32, Option<u32>),
        prior_pages: usize,
    ) -> Result<()> {
        assert!(!self.active);
        let win = d.after_window();
        d.settle(end.0, end.1)?;
        if win {
            d.step_first(end.0);
        }
        self.main = State::read(d);
        self.transfer(d, false, true, self.pages.len())?;
        if let Some(state) = self.side {
            self.transfer(d, true, false, prior_pages)?;
            state.install(d, self.at);
        } else {
            d.restore(self.at)?;
            self.copied += self.states.size / 2;
        }
        std::mem::swap(&mut self.slots, &mut d.slots);
        std::mem::swap(&mut self.short, &mut d.short);
        self.active = true;
        Ok(())
    }

    // The main image stays untouched. The other half holds one immutable
    // checkpoint for all remaining branches, including the tier mirror cursor.
    #[cfg(feature = "probe4")]
    pub(crate) fn freeze(&mut self, d: &mut Decoder, split: u32) -> Result<()> {
        assert!(self.active && self.side.is_none() && split >= self.at && self.covers(split));
        d.settle(split, None)?;
        self.transfer(d, true, true, self.pages.len())?;
        self.side = Some(State::read(d));
        Ok(())
    }

    #[cfg(feature = "probe4")]
    pub(crate) fn rewind(&mut self, d: &mut Decoder, split: u32) -> Result<()> {
        assert!(self.active);
        self.transfer(d, true, false, self.pages.len())?;
        self.side.expect("frozen checkpoint").install(d, split);
        Ok(())
    }

    pub fn leave(&mut self, d: &mut Decoder, resume: Option<(u32, Option<u32>)>) -> Result<()> {
        if !self.active {
            return Ok(());
        }
        let saved = if let Some(end) = resume {
            d.settle(end.0, end.1).and_then(|_| {
                self.side = Some(State::read(d));
                self.transfer(d, true, true, self.pages.len())
            })
        } else {
            Ok(())
        };
        std::mem::swap(&mut self.slots, &mut d.slots);
        std::mem::swap(&mut self.short, &mut d.short);
        self.active = false;
        self.transfer(d, false, false, self.pages.len())?;
        self.main.install(d, self.at);
        saved
    }

    pub fn covers(&self, through: u32) -> bool {
        through <= self.base() + self.pages.len() as u32 * PAGE
    }

    pub fn pages(&self) -> usize {
        self.pages.len()
    }
    pub fn bytes(&self) -> u64 {
        self.states.size + self.pages.iter().map(|p| p.size).sum::<u64>()
    }

    pub fn release(mut self, d: &mut Decoder) -> Result<u64> {
        let restored = self.leave(d, None);
        for slot in self.slots.drain(..) {
            d.free_cache(slot.buf);
        }
        restored.map(|()| self.copied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn growth_and_wrap() {
        for n in [
            511, 512, 513, 767, 768, 769, 2047, 2048, 2049, 4095, 4096, 4097,
        ] {
            assert_eq!(
                capacity(n),
                (n <= MAX).then_some(n.max(512).next_multiple_of(256))
            );
        }
        let mut c = AttnCache::plain(262144, 0, true);
        c.hot = 106496;
        for start in [106240, 106492, 106496, 106500, 131072] {
            let parts = spans(c, start, 256);
            assert_eq!(parts.iter().map(|p| p.1).sum::<u64>(), 256 * (1088 + 64));
            assert!(parts.iter().all(|(off, n)| *off + n <= c.ring()));
        }
    }
}
