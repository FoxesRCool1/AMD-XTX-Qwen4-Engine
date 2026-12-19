//! Measure a copy beside independent compute. The timestamp edges and the
//! join are on queue zero, so no cross-queue timestamp subtraction is needed.
use super::*;

impl Gpu {
    /// All inputs must have completed their previous submissions. Only `tail`
    /// may consume the copy, and neither input recording may use timestamps.
    pub fn probe_overlap(
        &self,
        compute: &Commands,
        copy: &Commands,
        mut tail: Recorder,
    ) -> Result<Timings> {
        assert!(
            std::ptr::eq(self, compute.gpu)
                && std::ptr::eq(self, copy.gpu)
                && std::ptr::eq(self, tail.gpu)
        );
        assert!(!compute.timed && !copy.timed && !tail.timed && !tail.span);
        assert_eq!(copy.n_dispatch, 0);
        let mut start = self.record_span()?;
        start.span = false; // only reset + timestamp zero
        let start = start.finish()?;
        tail.span = true; // timestamp one, without resetting
        let end = tail.finish()?;
        unsafe {
            let other = self.device.get_device_queue(self.queue_family, 1);
            let semaphore = || {
                self.device
                    .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                    .ctx("vkCreateSemaphore")
            };
            let begin = [semaphore()?];
            let _free_begin = Rollback(Some(|| self.device.destroy_semaphore(begin[0], None)));
            let ready = [semaphore()?];
            let _free_ready = Rollback(Some(|| self.device.destroy_semaphore(ready[0], None)));
            let stages = [vk::PipelineStageFlags::ALL_COMMANDS];
            let submit = |queue, infos: &[vk::SubmitInfo], fence| {
                self.device
                    .queue_submit(queue, infos, fence)
                    .ctx("vkQueueSubmit")
            };
            let run = self.run_with(&end, |fence| {
                submit(
                    self.queue,
                    &[
                        vk::SubmitInfo::default()
                            .command_buffers(&[start.cb])
                            .signal_semaphores(&begin),
                        vk::SubmitInfo::default().command_buffers(&[compute.cb]),
                    ],
                    vk::Fence::null(),
                )?;
                submit(
                    other,
                    &[vk::SubmitInfo::default()
                        .wait_semaphores(&begin)
                        .wait_dst_stage_mask(&stages)
                        .command_buffers(&[copy.cb])
                        .signal_semaphores(&ready)],
                    vk::Fence::null(),
                )?;
                submit(
                    self.queue,
                    &[vk::SubmitInfo::default()
                        .wait_semaphores(&ready)
                        .wait_dst_stage_mask(&stages)
                        .command_buffers(&[end.cb])],
                    fence,
                )
            });
            if run.is_err() {
                // A failed join can leave one of the first submissions live.
                let _ = self.device.device_wait_idle();
            }
            Ok(run?.expect("end stamp"))
        }
    }
}
