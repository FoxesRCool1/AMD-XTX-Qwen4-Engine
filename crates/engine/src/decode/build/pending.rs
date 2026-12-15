//! Roll back partially built decoder resources until the decoder owns them.
use super::*;

pub(super) fn initialize(d: Decoder<'_>, seqs: usize) -> Result<Decoder<'_>> {
    let mut d = Pending::new(d, Decoder::destroy);
    let gpu = d.gpu;
    {
        // greedy parameters for the drafts (llama.cpp drafts with the top-1 candidate)
        let b = unsafe { d.step.bytes_mut() };
        let g = SampleParams::greedy();
        let o = STEP_MTP_PARAMS as usize;
        b[o..o + g.as_bytes().len()].copy_from_slice(g.as_bytes());
    }
    d.rerecord()?;
    let (sb, ctr) = (&d.scratch.buffer, d.s.hcf.counter);
    gpu.once(|r| r.fill(sb, ctr - sb.addr, 16, 0))?;
    let wb = &d.wscratch.buffer;
    gpu.once(|r| r.fill(wb, 0, wb.size, 0))?;
    d.reset()?;
    d.seats_alloc(seqs)?;
    Ok(d.commit())
}

impl Kernels {
    pub(in crate::decode) fn destroy(self, g: &Gpu) {
        self.mv.destroy(g);
        self.hc.destroy(g);
        self.hcf.destroy(g);

        self.gdn.destroy(g);
        self.moe.destroy(g);
        self.attn.destroy(g);
        self.smp.destroy(g);
        self.ple.destroy(g);
        g.destroy_kernel(self.mtp_in);
        g.destroy_kernel(self.gather);
    }
}

#[test]
fn decoder_and_cache_allocation_failures_release_in_reverse_order() {
    use std::cell::RefCell;
    for fail_at in 0..=4 {
        let released = RefCell::new(Vec::new());
        let release = |id| released.borrow_mut().push(id);
        let allocate = |id| {
            if id == fail_at {
                Err(gpu::Error::OutOfBudget {
                    heap: Heap::Device,
                    need: 1,
                    free: 0,
                })
            } else {
                Ok(id)
            }
        };
        let attempt = || -> Result<_> {
            let scratch = Pending::new(allocate(0)?, release);
            let mut caches = Pending::new(Vec::new(), |v: Vec<_>| {
                v.into_iter().rev().for_each(release)
            });
            for id in 1..3 {
                caches.push(allocate(id)?);
            }
            let decoder = Pending::new((scratch.commit(), caches.commit()), |(s, v)| {
                v.into_iter().rev().for_each(release);
                release(s);
            });
            allocate(3)?; // finalization after ownership transfer
            Ok(decoder.commit())
        };
        assert_eq!(attempt().is_ok(), fail_at == 4);
        let expected = if fail_at == 4 {
            vec![]
        } else {
            (0..fail_at).rev().collect()
        };
        assert_eq!(*released.borrow(), expected);
    }
}
