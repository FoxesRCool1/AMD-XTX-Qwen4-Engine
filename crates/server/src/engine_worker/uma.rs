//! Integrated devices may expose multiple Vulkan heaps backed by the same RAM.
use super::*;
use gpu::Heap;

fn common_ram(integrated: bool, device: u32, bar: u32, host: u32) -> bool {
    integrated || host == device || host == bar
}

#[derive(Debug)]
struct Plan {
    weights: u64,
    ple: u64,
    staging: u64,
    decoder: u64,
    prefill: u64,
    checkpoints: u64,
    reserve: u64,
}

impl Plan {
    fn peak(&self) -> u64 {
        // Upload staging has been released before the decoder is constructed.
        self.weights
            + self.ple
            + self
                .staging
                .max(self.decoder + self.prefill + self.checkpoints)
            + self.reserve
    }
}

pub(super) fn check(
    g: &Gpu,
    w: &model::Weights,
    opt: &Options,
    special: &[u32],
) -> Result<bool, Failure> {
    let d = g.heap_index(Heap::Device).map_err(failure)?;
    let b = g.heap_index(Heap::Bar).map_err(failure)?;
    let h = g.heap_index(Heap::Host).map_err(failure)?;
    if !common_ram(g.integrated, d, b, h) {
        return Ok(false);
    }
    if opt.vision.is_some() {
        return Err(Failure::Unavailable(
            "shared RAM preflight currently supports text only".into(),
        ));
    }
    let available = gpu::available_ram().ok_or_else(|| {
        Failure::Unavailable("shared RAM preflight needs available physical memory".into())
    })?;
    let weights = engine::weights::serving_plan(
        &w.model,
        true,
        opt.host_expert_layers,
        opt.depth.drafts() > 0,
    );
    let mut decoder =
        engine::decode::text_buffers(opt.ctx, opt.hot, opt.kv_q8, opt.seqs).map_err(failure)?;
    if opt.depth.drafts() > 0 && opt.shortlist > 0 {
        let ids = spec::shortlist_ids(special, opt.shortlist);
        let ring = spec::SHORTLIST_RING;
        let n =
            Decoder::shortlist_static_len(&ids, ring).map_err(failure)? as u64 + u64::from(ring);
        decoder += n * (w.output.ty().row_bytes(2048) + 4);
    }
    let resident = engine::decode::resident_host_bytes(opt.ctx, opt.hot, opt.kv_q8, opt.seqs);
    let cap = opt
        .host_cache_budget
        .unwrap_or(u64::MAX)
        .saturating_sub(resident);
    let plan = Plan {
        weights: weights.arenas.iter().map(|(_, n)| n).sum(),
        ple: w.ngram.mapped_bytes,
        staging: 2 * engine::weights::STAGING,
        decoder,
        prefill: if gpu::window_prefill() {
            0
        } else {
            let n = Decoder::prefill_chunk().unwrap_or(1024);
            Decoder::prefill_plan_for_ring(opt.ctx, opt.hot, n).bytes()
                + Decoder::prefill_bar_bytes(n).next_multiple_of(gpu::ALIGN)
                + Decoder::prefill_gather_bytes(n, opt.seqs)
        },
        checkpoints: cap.min(engine::decode::checkpoint_capacity(opt.seqs)),
        reserve: opt.reserve.max(engine::decode::HOST_KEEP),
    };
    let peak = plan.peak();
    eprintln!("engine: shared RAM {plan:?} peak={peak} available={available}");
    if peak > available {
        return Err(Failure::Unavailable(format!(
            "shared RAM needs {peak} bytes including reserve, {available} available. Reduce --ctx or --seqs"
        )));
    }
    Ok(true)
}

#[test]
fn shared_and_separate() {
    assert!(common_ram(true, 0, 1, 2));
    assert!(common_ram(false, 0, 0, 0));
    assert!(!common_ram(false, 0, 0, 1)); // full ReBAR alone
    assert!(!common_ram(false, 0, 1, 2));
    let mut p = Plan {
        weights: 17,
        ple: 11,
        staging: 1,
        decoder: 3,
        prefill: 2,
        checkpoints: 2,
        reserve: 4,
    };
    assert_eq!(p.peak(), 39);
    p.staging = 8;
    assert_eq!(p.peak(), 40);
}

#[test]
fn shared_decoder_accounts_for_tiered_seats() {
    use engine::decode::{checkpoint_capacity, resident_host_bytes, text_buffers};
    let (ctx, hot) = (262144, 4096);
    let planes = resident_host_bytes(ctx, hot, true, 1);
    let one = text_buffers(ctx, hot, true, 1).unwrap();
    let two = text_buffers(ctx, hot, true, 2).unwrap();
    assert_eq!(resident_host_bytes(ctx, ctx, true, 2), 0);
    assert_eq!(resident_host_bytes(ctx, hot, true, 2), 2 * planes);
    assert!(one > planes && two > one + planes);
    // Step scratch and window scratch are shared, recurrent state is per seat.
    assert!(two < 2 * one);
    assert_eq!(checkpoint_capacity(2), 2 * checkpoint_capacity(1));
    assert!(text_buffers(ctx, hot, false, 1).unwrap() > one);
}
