use super::*;

impl Prefill {
    /// The actual ring determines attention scratch. The batch width determines
    /// how many tokens survive across the chunks of one routed expert dispatch.
    pub(in crate::decode::prefill) fn plan_on(
        name: Option<&str>,
        ctx: u32,
        hot: u32,
        t: u32,
        u: u32,
    ) -> (Addrs, PrefillPlan) {
        Self::logical(name, ctx, hot, t, borrow::storage(u))
    }
    pub(in crate::decode::prefill) fn logical(
        name: Option<&str>,
        ctx: u32,
        hot: u32,
        t: u32,
        u: u32,
    ) -> (Addrs, PrefillPlan) {
        let tiered = hot != 0 && hot < ctx;
        let attention = attn_s(0, t.into(), ctx, tiered).1;
        let tk = t;
        let t = t as u64;
        // GEMM operands in two f16 parts (near-f32 accuracy, 3× the products): the serving mode (decision
        // of 2026-12-05). PF_F16=1 = single f16 operands (1.5× faster, outside the gate of TODO 7.5).
        let ws = if split() { 2 } else { 1 };
        let families = vec![
            ("GDN", gdn_s(0, t, 0, split()).1),
            ("attention", attention),
            ("MoE", moe_s(0, t, 0, split()).1),
            ("PLE", ple_s(0, t).1),
            ("MTP", mtp_s(0, t, mtp_batch()).1),
        ];
        let fam_bytes = families.iter().map(|f| f.1).max().unwrap();
        let mut regions = Vec::new();
        let mut b = Bump(0);
        let mut take = |name: &'static str, n: u64| {
            let a = b.take(n);
            regions.push((name, n.next_multiple_of(256)));
            a
        };
        // The down GEMM consumes xn before the up GEMM writes g. The mid shader finishes
        // reading the down partials before the post shader writes the mixed activations.
        let xn_tiles = gemm::x_bytes(tk, 8192);
        // Family projection weights are live between mixers. In the mixer, the same
        // space holds the activation tiles and the two mixer weight matrices instead.
        let wd_bytes = ws * gemm::w_bytes(260, 8192);
        let wu_bytes = ws * gemm::w_bytes(8192, 256);
        let xn = take(
            "decoded weights | mixer input tiles",
            (2 * xn_tiles + wd_bytes + wu_bytes).max(ws * W_BYTES),
        );
        let wd = xn + 2 * xn_tiles;
        let mixed_tiles = gemm::x_bytes(tk, 2048);
        let mixed_f32 = t * 2048 * 4;
        let out_offset = mixed_f32 + 2 * mixed_tiles;
        let partials = take(
            "mixer down partials | mixed",
            (DOWN_SEGS as u64 * t * LI as u64 * 4).max(out_offset + mixed_f32),
        );
        // Batched experts overwrite the family region, up to the residual.
        // A single chunk keeps the residual before the family so the mixer
        // area can be used for cold blocks without touching attention inputs.
        let batch_family = (u > tk).then(|| {
            let fam = take("family region", fam_bytes);
            let used = fam + fam_bytes.next_multiple_of(256);
            take(
                "expert batch",
                batch::expert_bytes(u, xtx::eligible(name, tk, u)).saturating_sub(used),
            );
            fam
        });
        let res = take("residual", u as u64 * 8192 * 4);
        let scale = take("small", t * 16);
        let lo16 = take("small", gemm::x_bytes(tk, 256));
        let inj = [take("small", t * 16), take("small", t * 16)];
        let fam = batch_family.unwrap_or_else(|| take("family region", fam_bytes));
        let xn32 = take("exact-mode inputs", EXACT_MAX as u64 * 8192 * 4);
        let lo32 = take("exact-mode inputs", EXACT_MAX as u64 * 256 * 4);
        let lo16_lo = take("small", gemm::x_bytes(tk, 256));
        let hc = take("small", 8192 * 4);
        let dsum = take("small", t * 16 * 32);
        let wide = if u > t as u32 {
            batch::Wide::at(batch::Wide::bytes(u).map(|n| take("expert batch", n)))
        } else {
            batch::Wide::default()
        };
        let a = Addrs {
            res,
            xn16: xn,
            scale,
            li: partials,
            lo16,
            g: xn,
            mixed: partials,
            mixed16: partials + mixed_f32,
            inj,
            out: partials + out_offset,
            wd,
            wu: wd + wd_bytes,
            wbig: xn,
            fam,
            fam_bytes,
            xn32,
            lo32,
            xn16_lo: xn + xn_tiles,
            lo16_lo,
            mixed16_lo: partials + mixed_f32 + mixed_tiles,
            hc,
            dsum,
            stage: Stage::in_family(fam, fam_bytes, attention, ctx, tiered),
            step: 0,
            rounds: 0,
            ple: 0,
            wide,
        };
        // merge repeated names, first-seen order
        let mut merged: Vec<(&'static str, u64)> = Vec::new();
        for (n, v) in regions {
            match merged.iter_mut().find(|e| e.0 == n) {
                Some(e) => e.1 += v,
                None => merged.push((n, v)),
            }
        }
        debug_assert_eq!(merged.iter().map(|r| r.1).sum::<u64>(), b.0);
        (
            a,
            PrefillPlan {
                tokens: tk,
                regions: merged,
                families,
            },
        )
    }
}
