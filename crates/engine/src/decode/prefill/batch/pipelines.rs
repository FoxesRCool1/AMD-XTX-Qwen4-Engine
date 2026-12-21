use super::*;

impl Kernels {
    pub(in crate::decode::prefill) fn new(gpu: &Gpu) -> Result<Kernels> {
        Self::for_width(gpu, pf_batch())
    }
    pub(in crate::decode::prefill) fn for_width(gpu: &Gpu, width: u32) -> Result<Kernels> {
        let sort = |stage| {
            let spv = kernels::PF_MOE_SORT_BATCH;
            gpu.kernel("pf_moe_sort_batch", spv, 32, &[stage])
        };
        // the types `model::verify` admits; tiles one k-step ahead, row tiles of an item together
        let parts = window::partitions(width);
        let gate_up = if parts == 1 {
            gpu.kernel(
                "gemm_expgu_iq4_xs",
                kernels::GEMM_EXPGU_IQ4_XS,
                32,
                &[256, 1],
            )?
        } else {
            gpu.kernel(
                "xp_gemm_expgu_iq4_xs_window",
                kernels::XP_GEMM_EXPGU_IQ4_XS_WINDOW,
                32,
                &[256, 1, window::width(parts)],
            )?
        };
        let down = kernels::GEMM_EXP_Q4_K;
        let fast = xtx::enabled(gpu);
        Ok(Kernels {
            prefetch: fast
                .then(|| {
                    if parts > 1 {
                        return gpu.kernel(
                            "rl_window_stream",
                            kernels::RL_WINDOW_STREAM,
                            32,
                            &[256, 1, window::width(parts)],
                        );
                    }
                    gpu.kernel(
                        "pf_xtx_gemm_expgu_iq4_xs_mini",
                        kernels::PF_XTX_GEMM_EXPGU_IQ4_XS_MINI,
                        32,
                        &[256, 1],
                    )
                })
                .transpose()?,
            chain: fast
                .then(|| {
                    gpu.kernel(
                        "pf_xtx_gemm_exp_q4_k_mini",
                        kernels::PF_XTX_GEMM_EXP_Q4_K_MINI,
                        32,
                        &[0, 1, 0, 1],
                    )
                })
                .transpose()?,
            sort: [sort(0)?, sort(1)?, sort(2)?],
            #[cfg(all(test, feature = "kv-replay"))]
            gate_rows: 64,
            gate_up,
            down: gpu.kernel("gemm_exp_q4_k", down, 32, &[0, 1, 0, 1])?,
            gather: gpu.kernel("pf_moe_gather16", kernels::PF_MOE_GATHER16, 32, &[])?,
            combine: gpu.kernel("pf_moe_combine", kernels::PF_MOE_COMBINE, 32, &[])?,
        })
    }
    pub(in crate::decode::prefill) fn each(self) -> impl Iterator<Item = Kernel> {
        let rest = [self.gate_up, self.down, self.gather, self.combine];
        self.sort
            .into_iter()
            .chain(rest)
            .chain(self.prefetch)
            .chain(self.chain)
    }
}
