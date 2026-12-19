use super::*;

/// A load and all subsequent allocations use the same validated headroom.
/// The default leaves room for desktop growth. A smaller value is opt-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceKeep(u64);

impl Default for DeviceKeep {
    fn default() -> Self {
        Self(DEVICE_KEEP)
    }
}

impl DeviceKeep {
    pub fn from_mib(mib: u64) -> Option<Self> {
        if !(64..=262144).contains(&mib) {
            return None;
        }
        Some(Self(mib << 20))
    }

    pub fn bytes(self) -> u64 {
        self.0
    }
}

impl Gpu {
    pub fn set_device_keep(&mut self, keep: DeviceKeep) {
        self.admission.keep = keep;
    }

    pub fn device_keep(&self) -> u64 {
        self.admission.keep.bytes()
    }
}

#[test]
fn validate_before_conversion() {
    assert_eq!(DeviceKeep::default().bytes(), 256 << 20);
    for n in [0, 63, 262145, u64::MAX] {
        assert!(DeviceKeep::from_mib(n).is_none());
    }
    for n in [64, 256, 262144] {
        assert_eq!(DeviceKeep::from_mib(n).unwrap().bytes(), n << 20);
    }
}
