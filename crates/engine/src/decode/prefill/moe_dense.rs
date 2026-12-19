//! The parts of the MoE sublayer that a chunk and an expert batch share.

use super::*;

args!(ExpGuArgs {
    wg: u64,
    wu: u64,
    w_stride: u64,
    items: u64,
    b: u64,
    h: u64,
    row_bytes: u32,
    k: u32,
    rows: u32,
    pad: u32
});

impl<'g> Decoder<'g> {
    /// Router, shared expert and gate logit of a chunk up to the shared expert's packed SwiGLU; `n` = the
    /// tokens that are routed. Returns the shared expert's down product, whose weights are decoded: it
    /// can run after the next barrier.
    pub(super) fn pf_moe_dense(
        &self,
        r: &mut Recorder<'g>,
        pf: &Prefill,
        w: &MoeW,
        s: &MoeS,
        padded: u32,
        n: u32,
    ) -> Prod {
        let (a, g) = (&pf.a, &pf.gemm);
        let mut wb = Bump(a.wbig);
        let w_router = wb.take(pf.gemm.w_scratch(256, 2048));
        let w_sg = wb.take(pf.gemm.w_scratch(FF, 2048));
        let w_su = wb.take(pf.gemm.w_scratch(FF, 2048));
        let w_gi = wb.take(pf.gemm.w_scratch(1, 2048));
        let w_sd = wb.take(pf.gemm.w_scratch(2048, FF));
        assert_eq!(wb.0 - a.wbig, moe_weight_bytes(g.split));
        let mixed = |role, m: &crate::moe::Mat, rows, wt, c, cs| Prod {
            role,
            ty: m.ty,
            w: m.addr,
            k: 2048,
            rows,
            wt,
            x16: a.mixed16,
            x16_lo: a.mixed16_lo,
            x32: a.mixed,
            xs: 2048,
            c,
            cs,
        };
        let first = [
            mixed("gemm_f16:router", &w.router, 256, w_router, s.logits, 256),
            mixed("gemm_f16:sh_gate", &w.sh_gate, FF, w_sg, s.sg, FF),
            mixed("gemm_f16:sh_up", &w.sh_up, FF, w_su, s.su, FF),
            mixed("gemm_f16:sh_gin", &w.sh_gate_inp, 1, w_gi, s.sgate, 64),
        ];
        let sd = Prod {
            role: "gemm_f16:sh_down",
            ty: w.sh_down.ty,
            w: w.sh_down.addr,
            k: FF,
            rows: 2048,
            wt: w_sd,
            x16: s.sh16,
            x16_lo: s.sh16_lo,
            x32: s.sh,
            xs: FF,
            // The final combine reads each shared-expert value before replacing it.
            c: a.out,
            cs: 2048,
        };
        r.phase("moe_decode");
        for p in first.iter().chain([&sd]) {
            self.pf_dec(r, pf, p);
        }
        r.barrier();
        r.phase("moe_route");
        self.pf_mul(r, pf, &first[0], padded);
        r.phase("moe_shared");
        for p in &first[1..] {
            self.pf_mul(r, pf, p, padded);
        }
        r.barrier();
        r.phase("moe_route");
        r.dispatch(
            &self.k.moe.route,
            [n, 1, 1],
            &RouteArgs {
                logits: s.logits,
                ids: s.ids,
                wts: s.wts,
            },
        );
        r.phase("moe_shared");
        self.pf_swiglu(r, s.sg, s.su, s.sh, n * FF);
        r.barrier();
        g.record_pack(r, s.sh, FF, FF, n, s.sh16, s.sh16_lo);
        sd
    }

    /// h = silu(g) · u over `cnt` values.
    pub(super) fn pf_swiglu(&self, r: &mut Recorder<'g>, g: u64, u: u64, h: u64, cnt: u32) {
        r.dispatch(
            &self.k.moe.swiglu,
            [cnt / 256, 1, 1],
            &SwigluArgs {
                g,
                u,
                h,
                n: cnt,
                pad: 0,
            },
        )
    }

    /// Gate, up and SwiGLU of the routed experts in one kernel ([`Prefill::exp_gu`]): pair tiles `x16p` →
    /// pair tiles `h16` for the work items at `list`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pf_gate_up(
        &self,
        r: &mut Recorder<'g>,
        kernel: &Kernel,
        grid: [u32; 3],
        w: &MoeW,
        list: u64,
        x16p: u64,
        h16: u64,
    ) {
        r.dispatch(
            kernel,
            grid,
            &ExpGuArgs {
                wg: w.gate.addr,
                wu: w.up.addr,
                w_stride: w.gate.stride,
                items: list,
                b: x16p,
                h: h16,
                row_bytes: w.gate.ty.row_bytes(2048) as u32,
                k: 2048,
                rows: FF,
                pad: 0,
            },
        );
    }
}
