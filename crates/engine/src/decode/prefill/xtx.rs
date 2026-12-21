//! Automatic XTX F16 prefill. Keep the prepared BA producer and reader together.
use super::*;

pub(super) fn enabled(gpu: &Gpu) -> bool {
    eligible(Some(&gpu.name), pf_max(), pf_batch())
}

// A plan without a device name must cover either device. Named plans and
// the live allocation only include staging when the kernels can use it.
pub(super) fn eligible(name: Option<&str>, chunk: u32, batch: u32) -> bool {
    chunk == 2048
        && (batch == 8192 || super::borrow::enabled(batch))
        && name.is_none_or(chunk::is_xtx)
        && prefill_format() == PrefillFormat::F16
        && matches!(
            std::env::var("PF_XTX_PREFILL").as_deref(),
            Err(std::env::VarError::NotPresent) | Ok("1")
        )
        && [
            "PF_EXACT",
            "PF_GDN_PREP",
            "PF_GDN_WG",
            "PF_HC_FUSE",
            "PF_HC_FUSE_ABL",
            "PF_SINGLE",
            "PF_EXP_GU",
            "PF_MOE_MV",
            "PF_LAYERS",
        ]
        .iter()
        .all(|key| std::env::var_os(key).is_none())
}

pub(super) struct Fused {
    pub(super) conv: Kernel,
    pub(super) norm: Kernel,
}

impl Fused {
    pub(super) fn new(gpu: &Gpu) -> Result<Self> {
        Ok(Self {
            conv: gpu.kernel(
                "pf_xtx_gdn_conv_gate",
                kernels::PF_XTX_GDN_CONV_GATE,
                32,
                &[4, 1],
            )?,
            norm: gpu.kernel(
                "pf_xtx_gdn_norm_pack",
                kernels::PF_XTX_GDN_NORM_PACK,
                32,
                &[],
            )?,
        })
    }

    pub(super) fn projection(&self, role: &str, n: u32) -> Option<gemm::Form> {
        if n != 2048 {
            return None;
        }
        let ahead = match role {
            "gemm_f16:qkvz" | "gemm_f16:ssm_out" => 2,
            "gemm_f16:ba" => 4,
            _ => return None,
        };
        Some(gemm::Form {
            wm: 1,
            xrows: false,
            ahead,
        })
    }
}

pub(super) fn upmix(gpu: &Gpu) -> Result<(Kernel, [u32; 4])> {
    Ok((
        gpu.kernel(
            "pf_xtx_hc_register",
            kernels::PF_XTX_HC_REGISTER,
            32,
            &[64, 1, 1, 2],
        )?,
        [2, 2, 1, 1],
    ))
}
pub(super) fn delta(gpu: &Gpu) -> Result<(Kernel, u32)> {
    Ok((
        gpu.kernel(
            "pf_xtx_gdn_pair",
            kernels::PF_XTX_GDN_PAIR,
            32,
            &[256, 2, 3, 0],
        )?,
        4,
    ))
}

impl Prefill {
    pub(super) fn plan(ctx: u32, hot: u32, chunk: u32, batch: u32) -> (Addrs, PrefillPlan) {
        Self::plan_on(None, ctx, hot, chunk, batch)
    }
}

impl Decoder<'_> {
    /// Whether a given admitted layout selects the XTX F16 kernels.
    pub fn xtx_prefill_for(name: &str, chunk: u32, batch: u32) -> bool {
        eligible(Some(name), chunk, batch)
    }

    /// Use the same device test for planning, memory reports and actual allocation.
    pub fn prefill_batch_plan_on(
        name: Option<&str>,
        ctx: u32,
        hot: u32,
        chunk: u32,
        batch: u32,
    ) -> PrefillPlan {
        Prefill::plan_on(name, ctx, hot, chunk, batch).1
    }
}
