//! Completion and session statistics for a finished generation.
use super::*;

impl<'w> Run<'w> {
    /// Answers the job with `g`'s statistics.
    pub(in crate::engine_worker) fn report(
        &mut self,
        shop: &mut Shop<'w, '_, '_>,
        mut g: Generated,
        shared: bool,
    ) {
        // SAFETY: `self.inputs` is alive
        let req = &unsafe { self.inputs.get() }.req;
        let dec = &mut *shop.dec;
        // blocks promoted into the slot cache during this request (a failed read leaves it unknown)
        let promoted = match (dec.kv_hot().is_some(), dec.slot_promotions()) {
            (true, Ok(p)) => {
                let d = [0, 1].map(|g| p[g].saturating_sub(shop.promoted_last[g]));
                shop.promoted_last = p;
                Some(d)
            }
            _ => None,
        };
        let (tier, tier0) = (dec.tier_acc(), self.tier0);
        if let Some(mut cold) = self.cold_park.take() {
            // The cold reset preceded both stages of generation.
            std::mem::swap(&mut g.stats.cache_events, &mut cold.cache_events);
            g.stats.append_cache(&mut cold);
        }
        if req.side().is_none()
            && let Some(f) = shop.round_log.as_mut()
        {
            write_rounds(f, &req.prompt, self.seed, &g);
            if let Some(path) = &shop.opt.token_log {
                let trace = self.trace.take().map(|v| v.finish(&g));
                crate::rounds::write_tokens(path, req.prompt.len(), self.seed, &g.tokens, trace);
            }
        }
        #[cfg(feature = "transfer-profile")]
        shop.g.report_transfers("request");
        let s = &mut g.stats;
        let session = SessionTimes {
            h20: self.h20.take(),
            checkpoint: self.checkpoint.take(),
            swarm: s.swarm.take(),
            pair_rounds: s.pair_rounds,
            sibling_rounds: self.sibling_rounds,
            prefill_wait_s: s.prefill_wait_s,
            resume: s.resume.as_str(),
            ckpt_n: s.ckpts,
            ckpt_s: s.ckpt_s,
            flip_n: tier.flips - tier0.flips,
            flip_s: tier.flip_s - tier0.flip_s,
            tier_s: tier.tier_s - tier0.tier_s,
            pre_resume_s: s.pre_resume_s,
            pre_short_s: s.pre_short_s,
            pre_join_s: s.pre_join_s,
            park_refused: s.park_refused,
            cache_events: std::mem::take(&mut s.cache_events),
            cache_memory: Some(shop.sess.cache_memory(dec)),
            evicted_n: s.evicted,
            thinned_n: s.thinned,
            // the counters are the sequence's: no difference across a switch or beside a second job
            slot_promotions: promoted.filter(|_| !s.switched && !shared),
            seq: s.seq,
            switched: s.switched,
            switch_s: s.switch_s,
        };
        if session.park_refused || s.evicted > 0 {
            eprintln!(
                "engine: sessions: the live sequence {}, {} parked released, {} checkpoints thinned",
                if session.park_refused {
                    "found no room and is lost"
                } else {
                    "was parked"
                },
                s.evicted,
                s.thinned
            );
        }
        let mut st = gen_stats(&g, req, shop.load_s, self.t_req, self.image, session);
        st.queue_s = self.queue_s;
        self.sink.take().unwrap().finish(Ok(st));
        shop.load_s = 0.0;
    }
}
