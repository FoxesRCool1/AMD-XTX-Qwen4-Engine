//! Optional recording of the serial sweep, including the single-chunk tail.
//! All GPU times use the submitting queue's original fence and query pool.
use super::*;
use std::sync::OnceLock;

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    cfg!(feature = "kv-sweep")
        && trace::on()
        && *ON.get_or_init(|| {
            std::env::var("PF_KV_TRACE").as_deref() == Ok("1")
                && std::env::var("PF_KV_SWEEP").as_deref() == Ok("pinned")
        })
}

impl<'g> Decoder<'g> {
    pub(in crate::decode) fn kv_trace(&self) -> bool {
        self.sweeping() && enabled()
    }

    pub(super) fn kv_recorder(&self, pos: u32) -> Result<Recorder<'g>> {
        if self.timed || profile::enabled() {
            return Err(gpu::Error::Missing("conflicting KV timers".into()));
        }
        match rf::selected(pos, self.kv_hot())? {
            None => self.gpu.record_span(),
            Some(detail) => self.gpu.record_roofline(detail),
        }
    }

    pub(super) fn kv_submit(
        &self,
        cmd: &mut Commands<'g>,
        pf: &Prefill,
        pos: u32,
        group: usize,
        nr: u32,
        start: f64,
    ) -> Result<Option<gpu::Timings>> {
        let gpu = self.gpu;
        let clock = gpu.clock();
        let recording = trace::mono() - start;
        let t = gpu
            .run(cmd)?
            .ok_or_else(|| gpu::Error::Missing("missing KV timestamps".into()))?;
        let c = gpu.clock() - clock;
        let phases = cmd.take_roofline();
        let mode = match phases.as_deref() {
            None => "depth",
            Some(r) if r.detail => "detail",
            Some(_) => "groups",
        };
        eprintln!(
            "kv_submit {pos} {group} {mode} {} {} {} {} {} {} {} {} {}",
            (t.total_us * 1000.).round() as u64,
            t.each.len() + 1,
            gpu.queue_family,
            gpu.ts_valid_bits,
            gpu.ts_period_ns,
            recording,
            c.submit_s,
            c.wait_s,
            c.stamps_s
        );
        if let Some(rf) = phases {
            rf::kv_phases(pos, group, pf, &rf, &t)?;
            if rf.detail && group + 1 == nr.div_ceil(pf_max()) as usize {
                let mut lines = String::new();
                rf::experts::emit(gpu, pf, pos, nr, &mut lines)?;
                eprint!("{lines}");
            }
        }
        Ok(Some(t))
    }
}

pub(in crate::decode) fn once(
    gpu: &Gpu,
    measured: bool,
    kind: &str,
    pos: u32,
    build: impl FnOnce(&mut Recorder<'_>) -> u64,
) -> Result<()> {
    if !measured {
        return gpu.once(|r| {
            build(r);
        });
    }
    let mut r = gpu.record_span()?;
    let bytes = build(&mut r);
    let cmd = r.finish()?;
    let t = gpu
        .run(&cmd)?
        .ok_or_else(|| gpu::Error::Missing("missing handoff time".into()))?;
    eprintln!(
        "kv_finish {pos} {kind} {bytes} {}",
        (t.total_us * 1000.).round() as u64
    );
    Ok(())
}
