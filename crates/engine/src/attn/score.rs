use super::*;

impl AttnKernels {
    /// `pf_attn_score` with split or single-f16 queries and `kt` pairs of key tiles per workgroup.
    pub fn score_mm_kernel(gpu: &Gpu, split: bool, kt: u32) -> Result<Kernel> {
        gpu.kernel(
            "pf_attn_score",
            kernels::PF_ATTN_SCORE,
            32,
            &[split as u32, kt],
        )
    }
}
