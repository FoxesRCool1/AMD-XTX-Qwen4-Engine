//! Only the two routed row kernels can read a replica directory.
use super::*;

impl MatVec {
    pub(super) fn routed_table(
        &self,
        args: &mut MvArgs,
        ty: GgmlType,
    ) -> Option<(&'static str, &'static [u8])> {
        if args.ids == 0 {
            return None;
        }
        let &(_, addr) = self
            .expert_tables
            .iter()
            .find(|(source, _)| *source == args.w)?;
        let kernel = match ty {
            GgmlType::IQ4_XS => ("ek_mvr_iq4_xs", kernels::EK_MVR_IQ4_XS),
            GgmlType::Q4_K => ("ek_mvr_q4_k", kernels::EK_MVR_Q4_K),
            _ => return None,
        };
        args.w = addr;
        Some(kernel)
    }
}
