//! Text-only diagnostic mode. Never create or bind a cooperative shader in this mode.
use super::*;
use std::sync::OnceLock;

pub fn window_prefill() -> bool {
    static QUIET: OnceLock<bool> = OnceLock::new();
    *QUIET.get_or_init(|| std::env::var("AMD_ENGINE_NO_WMMA").as_deref() == Ok("1"))
}

fn supported(p: &vk::CooperativeMatrixPropertiesKHR<'_>) -> bool {
    use vk::ComponentTypeKHR as T;
    (p.m_size, p.n_size, p.k_size) == (16, 16, 16)
        && p.scope == vk::ScopeKHR::SUBGROUP
        && (p.a_type, p.b_type, p.c_type, p.result_type)
            == (T::FLOAT16, T::FLOAT16, T::FLOAT32, T::FLOAT32)
        && p.saturating_accumulation == 0
}

pub(super) fn check(
    entry: &ash::Entry,
    instance: &ash::Instance,
    dev: vk::PhysicalDevice,
    driver: vk::DriverId,
) -> Result<()> {
    let path = if window_prefill() {
        "text windows"
    } else {
        "cooperative"
    };
    eprintln!(
        "amd-engine: OS={} Vulkan driver={driver:?} prefill={path}",
        std::env::consts::OS
    );
    if window_prefill() {
        return Ok(());
    }
    if cfg!(windows) && driver == vk::DriverId::AMD_PROPRIETARY {
        return Err(Error::Missing(
            "unverified Windows cooperative path, set AMD_ENGINE_NO_WMMA=1 for text windows".into(),
        ));
    }
    let api = ash::khr::cooperative_matrix::Instance::new(entry, instance);
    let mut feature = vk::PhysicalDeviceCooperativeMatrixFeaturesKHR::default();
    let mut stages = vk::PhysicalDeviceCooperativeMatrixPropertiesKHR::default();
    // SAFETY: dev belongs to this live instance and the extension was enumerated.
    let shapes = unsafe {
        instance.get_physical_device_features2(
            dev,
            &mut vk::PhysicalDeviceFeatures2::default().push_next(&mut feature),
        );
        instance.get_physical_device_properties2(
            dev,
            &mut vk::PhysicalDeviceProperties2::default().push_next(&mut stages),
        );
        api.get_physical_device_cooperative_matrix_properties(dev)
            .ctx("vkGetPhysicalDeviceCooperativeMatrixPropertiesKHR")?
    };
    if std::env::var_os("AMD_ENGINE_GPU_REPORT").is_some() {
        for p in &shapes {
            eprintln!(
                "matrix {}x{}x{} {:?} {:?} {:?} -> {:?} {:?}",
                p.m_size, p.n_size, p.k_size, p.a_type, p.b_type, p.c_type, p.result_type, p.scope
            );
        }
    }
    if feature.cooperative_matrix == 0
        || !stages
            .cooperative_matrix_supported_stages
            .contains(vk::ShaderStageFlags::COMPUTE)
        || !shapes.iter().any(supported)
    {
        return Err(Error::Missing("need subgroup FP16 × FP16 → FP32 16×16×16 compute, or set AMD_ENGINE_NO_WMMA=1 for text windows".into()));
    }
    Ok(())
}

// SPIR-V begins with a five-word header and contiguous OpCapability instructions.
// Check the actual module, including future shaders, independently of its debug label.
pub(super) fn cooperative(code: &[u32]) -> bool {
    code.get(5..)
        .unwrap_or_default()
        .chunks_exact(2)
        .take_while(|op| op[0] == (2 << 16) | 17)
        .any(|op| op[1] == 6022)
}

#[test]
fn check_shape_and_module() {
    use vk::ComponentTypeKHR as T;
    let mut shape = vk::CooperativeMatrixPropertiesKHR::default()
        .m_size(16)
        .n_size(16)
        .k_size(16)
        .scope(vk::ScopeKHR::SUBGROUP)
        .a_type(T::FLOAT16)
        .b_type(T::FLOAT16)
        .c_type(T::FLOAT32)
        .result_type(T::FLOAT32);
    assert!(supported(&shape));
    shape.k_size = 32;
    assert!(!supported(&shape));
    for (spv, expected) in [
        (kernels::GEMM_F16, true),
        (kernels::PF_ATTN_SCORE, true),
        (kernels::MV_F32, false),
    ] {
        let code = ash::util::read_spv(&mut std::io::Cursor::new(spv)).unwrap();
        assert_eq!(cooperative(&code), expected);
    }
}
