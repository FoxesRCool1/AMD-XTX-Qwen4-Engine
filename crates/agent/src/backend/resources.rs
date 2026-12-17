//! Resident workers preallocate every seat. Charge their physical heaps once,
//! then bound the host cache transition separately from the resident planes.
use super::*;
use inference::{MemoryPlan, MemoryPlanner};

pub(crate) struct Resident<'a>(pub &'a Value);

impl MemoryPlanner for Resident<'_> {
    fn estimate(&self, sequences: &[usize]) -> Result<MemoryPlan> {
        let c = self.0;
        let r = &c["resources"];
        ensure!(r["schema"] == 1, Failure::MissingCapability);
        let slots = c["seqs"].as_u64().context("missing seat count")?;
        let limit = c["seq_ctx"].as_u64().context("missing window")?;
        ensure!(
            !sequences.is_empty()
                && sequences.len() as u64 <= slots
                && sequences.iter().all(|n| *n > 0 && *n as u64 <= limit),
            Failure::ContextTooLong
        );
        let heap = |name: &str| r[name]["bytes"].as_u64().context("missing heap bytes");
        let device_bytes = heap("device")?
            .checked_add(heap("bar")?)
            .context("device memory overflow")?;
        let host_bytes = heap("host")?
            .checked_add(
                c["ngram"]["mapped_bytes"]
                    .as_u64()
                    .context("missing mapped bytes")?,
            )
            .context("host memory overflow")?;
        let peak_scratch_bytes = c["prefill_scratch_bytes"]
            .as_u64()
            .context("unknown prefill scratch")?;
        ensure!(peak_scratch_bytes <= device_bytes, Failure::InvalidOutput);
        Ok(MemoryPlan {
            device_bytes,
            host_bytes,
            peak_scratch_bytes,
        })
    }
}

pub(crate) fn parallel_ready(c: &Value) -> bool {
    let r = &c["resources"];
    Resident(c).estimate(&[1, 1]).is_ok()
        && r["device_free"]
            .as_u64()
            .zip(r["device_keep"].as_u64())
            .is_some_and(|(free, keep)| keep > 0 && free >= keep)
}

#[test]
fn shared_seats_charge_the_instance_once_and_require_headroom() {
    let mut c = json!({"seqs":2,"seq_ctx":1024,"prefill_scratch_bytes":4,
        "ngram":{"mapped_bytes":20},"resources":{"schema":1,"device":{"bytes":100},
        "bar":{"bytes":5},"host":{"bytes":10},"device_keep":8}});
    for seqs in [&[512][..], &[512, 1024]] {
        let p = Resident(&c).estimate(seqs).unwrap();
        assert_eq!(
            (p.device_bytes, p.host_bytes, p.peak_scratch_bytes),
            (105, 30, 4)
        );
    }
    assert!(Resident(&c).estimate(&[1025]).is_err());
    assert!(Resident(&c).estimate(&[1, 1, 1]).is_err());
    assert!(!parallel_ready(&c));
    c["resources"]["device_free"] = json!(7);
    assert!(!parallel_ready(&c));
    c["resources"]["device_free"] = json!(8);
    assert!(parallel_ready(&c));
    c["resources"]["bar"]["bytes"] = json!(u64::MAX);
    assert!(!parallel_ready(&c));
}
