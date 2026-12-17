//! SPIR-V of every shader in `kernels/`, one `pub const NAME: &[u8]` each.
include!(concat!(env!("OUT_DIR"), "/kernels.rs"));
