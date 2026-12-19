use super::*;

/// Synthetic buffer for CPU range checks (no device behind it).
pub(super) fn buffer(size: u64) -> Buffer {
    Buffer {
        buf: vk::Buffer::null(),
        offset: 0,
        mem: vk::DeviceMemory::null(),
        size,
        addr: 0x8000_4000_0000,
        ptr: std::ptr::null_mut(),
        heap: Heap::Device,
    }
}

#[test]
fn check_takes_ranges_inside() {
    let b = buffer(4096);
    b.check("fill", 0, 4096);
    b.check("fill", 4092, 4);
    b.check("copy source", 4096, 0);
}

#[test]
#[should_panic(expected = "fill out of bounds: 8 B at offset 0xffc of a buffer of 4096 B")]
fn check_refuses_the_end() {
    buffer(4096).check("fill", 4092, 8);
}

/// 2026-12-11: an offset that was never made an address, minus the buffer's address, in a release
/// build (no overflow check) — as an offset it is far outside, and offset + size may wrap back inside.
#[test]
#[should_panic(expected = "out of bounds")]
fn check_refuses_a_wrapped_offset() {
    let b = buffer(1 << 30);
    b.check("fill", 0x1638_2000u64.wrapping_sub(b.addr), 65536);
}

/// A kernel address below the buffer (an offset that was never made an address) is refused.
#[test]
#[should_panic(expected = "stage map out of bounds")]
fn check_addr_refuses_an_offset() {
    buffer(1 << 30).check_addr("stage map", 0x1638_2000, 65536);
}

#[test]
fn check_addr_takes_addresses_inside() {
    let b = buffer(1 << 20);
    b.check_addr("stage", b.addr + 4096, 8192);
}

#[test]
#[should_panic(expected = "out of bounds")]
fn check_refuses_a_sum_that_wraps() {
    buffer(4096).check("copy destination", u64::MAX - 15, 32);
}
