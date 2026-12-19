use super::*;

impl Buffer {
    /// A device-only subrange of one allocation. Copy/fill offsets are relative
    /// to the view, shader addresses already include the subrange offset.
    ///
    /// # Safety
    /// The owner must outlive all commands using the view. Synchronize accesses
    /// through overlapping views just as for ranges of the original buffer.
    pub unsafe fn device_view(&self, offset: u64, size: u64) -> Buffer {
        assert_eq!(self.heap, Heap::Device);
        assert!(offset.is_multiple_of(ALIGN) && size > 0);
        self.check("device view", offset, size);
        Buffer {
            buf: self.buf,
            mem: vk::DeviceMemory::null(),
            offset: self.offset + offset,
            addr: self.addr + offset,
            size,
            heap: self.heap,
            ptr: std::ptr::null_mut(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::buffer;

    #[test]
    fn nested_offsets_follow_the_shader_address() {
        let owner = buffer(4096);
        // SAFETY: synthetic handles are never submitted.
        let view = unsafe { owner.device_view(1024, 2048) };
        let plane = unsafe { view.device_view(256, 512) };
        assert_eq!(plane.addr, owner.addr + 1280);
        assert_eq!(plane.offset, 1280);
        assert_eq!(plane.size, 512);
        plane.check_addr("plane", plane.addr, plane.size);
    }

    #[test]
    #[should_panic(expected = "out of bounds")]
    fn nested_views_cannot_escape_their_parent() {
        let owner = buffer(4096);
        // SAFETY: synthetic handles are never submitted.
        let view = unsafe { owner.device_view(1024, 2048) };
        let _ = unsafe { view.device_view(1792, 512) };
    }

    #[test]
    #[should_panic]
    fn unaligned_views_are_rejected() {
        let owner = buffer(4096);
        // SAFETY: synthetic handles are never submitted.
        let _ = unsafe { owner.device_view(4, 256) };
    }
}
