//! Exercise an inner checkpoint before the first shrink and one after a wrap.
use super::*;
const LAST: u32 = 12 * BATCH + 287;
const EARLY: u32 = 6 * BATCH + PAGE;
const LATE: u32 = 11 * BATCH + PAGE;

pub(super) fn check(_: &Gpu, d: Decoder, w: &model::Weights, ids: &[u32]) -> Result<()> {
    compare(d, w, ids, LAST, [LATE, 90112, 88064, EARLY], false)
}

#[test]
#[ignore = "isolated XTX, two 499999-position passes, same settings as handoff"]
fn deep_handoff() -> Result<()> {
    with_decoder(true, |_, d, w, ids| {
        compare(d, w, ids, 499999, [497664, 491520, 409600, 90112], false)
    })
}

#[test]
#[ignore = "isolated XTX, compare an early transition to the tiered reader"]
fn bounded_handoff() -> Result<()> {
    with_decoder(true, |_, d, w, ids| {
        let last: u32 = std::env::var("PF_KV_COMPARE_N").unwrap().parse().unwrap();
        assert!(matches!(last, 32768 | 131072 | 262144 | 500000));
        let cut = if last == 32768 { 16384 } else { 98304 };
        let before = (last - 1) / PAGE * PAGE;
        compare(d, w, ids, last, [before, cut + PAGE, cut, cut - PAGE], true)
    })
}

fn compare(
    mut d: Decoder,
    w: &model::Weights,
    ids: &[u32],
    last: u32,
    rollback: [u32; 4],
    bounded: bool,
) -> Result<()> {
    // Teacher-force the same eight tokens, including beyond the RF fixture.
    let mut ids = ids.to_vec();
    ids.extend_from_within(..8);
    let mut baseline = Vec::new();
    let mut snapshots = Vec::new();
    let small = if last == 32768 { 8 } else { 48 };
    for (mode, pages, tag) in [
        ("x", 280, 0),
        ("bounded", small, 0x12345678),
        ("plain", 280, 0xdeadbeef),
        ("pinned-280", 280, 0xabababab),
        ("pinned-440", 440, 0x55555555),
    ] {
        let transition = mode == "bounded";
        if mode != "x" && transition != bounded {
            continue;
        }
        if !bounded && last > LAST && !matches!(mode, "x" | "pinned-280") {
            continue;
        }
        d.reset()?;
        let pool = d.sweep.as_mut().expect("launch with PF_KV_SWEEP=pinned");
        pool.pinned = transition || mode.starts_with("pinned");
        pool.layout = Layout::for_mode(CTX, d.kv_hot, pages, transition)?;
        // Never allow an unwritten range to pass by inheriting identical data
        // from the preceding arm. Only sweep-owned storage needs poisoning.
        if mode != "x" {
            d.gpu.once(|r| {
                r.fill(&pool.buf, 0, pool.buf.size, tag);
                for host in &d.hosts[..10] {
                    for plane in 0..2 {
                        r.fill(
                            host,
                            plane * u64::from(CTX) * CELL,
                            u64::from(last) * CELL,
                            tag,
                        );
                    }
                }
                r.barrier();
            })?;
        }
        let stage = d.set_pf_stage_extension(true, None)?.unwrap();
        assert_eq!(stage, (true, 25178));
        d.pf.as_mut().unwrap().stage_samples = None;
        let mut words = Vec::new();
        let mut pos = 0;
        while pos < last {
            let tail = (last - 1) / PAGE * PAGE;
            let end = if pos >= tail {
                last
            } else {
                (pos + BATCH).min(tail)
            };
            let tokens = &ids[pos as usize..end as usize];
            let mut rows = vec![0.; tokens.len() * ple::WIDTH];
            ple::prompt_into(w, &ids[..pos as usize], tokens, &mut rows);
            if mode != "x" {
                d.sweep_step(pos, end - pos, last)?;
                assert_eq!(d.sweeping(), !transition || end <= pages * PAGE);
            }
            let marks: Vec<_> = rollback
                .into_iter()
                .filter(|&e| pos < e && e < end)
                .rev()
                .collect();
            // The final partial chunk fits the single-chunk selection dump.
            // Enable it after route selection, so it cannot disable the sweep.
            if end == last {
                assert!(end - pos <= PAGE);
                d.set_pf_sel_dump(true)?;
            }
            d.prefill_marked(tokens, pos, &rows, true, &marks)?;
            if end == last {
                assert_eq!(d.sweeping(), mode != "x" && !transition);
                for row in d.pf_sel()? {
                    for blocks in row {
                        words.push(blocks.len() as u32);
                        words.extend(blocks);
                    }
                }
                d.set_pf_sel_dump(false)?;
            }
            if mode != "x" && end == 90112 {
                assert!(!d.export_snapshot(0..end, |_, _| panic!("temporary snapshot published"))?);
            }
            words.extend(
                d.prefill_residual(end - pos - 1)?
                    .into_iter()
                    .map(f32::to_bits),
            );
            if rollback.contains(&end) {
                d.checkpoint(end, None)?;
            }
            pos = end;
        }
        d.sweep_finish()?;
        assert!(!d.sweeping());
        d.checkpoint(last, None)?;
        assert!(d.export_snapshot(0..last, |parts, _| {
            for (i, p) in parts.iter().enumerate() {
                // Keep a digest per logical plane. A second full history
                // would consume over five GiB in the deep test.
                let fingerprint = (p.len(), benchrun::sha256_stdin(p).unwrap());
                if mode == "x" {
                    snapshots.push(fingerprint);
                } else {
                    assert_eq!(fingerprint, snapshots[i], "{mode} snapshot part {i}");
                }
            }
            assert_eq!(snapshots.len(), parts.len());
            true
        })?);
        for at in std::iter::once(last).chain(rollback) {
            if at != last {
                d.restore(at)?;
            }
            for pos in at as usize..at as usize + 8 {
                let mut row = [0.; ple::WIDTH];
                ple::window_into(w, &ids[..pos], &ids[pos..=pos], &mut row);
                let (draft, _) = d.draft(ids[pos], pos as u32, 2)?;
                for t in draft {
                    words.extend([t.token, t.margin.to_bits()]);
                }
                words.push(
                    d.step(ids[pos], pos as u32, &row, &SampleParams::greedy())?
                        .0
                        .token,
                );
                words.extend(d.logits()?.into_iter().map(|x| {
                    assert!(x.is_finite());
                    x.to_bits()
                }));
            }
        }
        println!(
            "handoff mode={mode} snapshot_bytes={} words={}",
            snapshots.iter().map(|p| p.0).sum::<usize>(),
            words.len()
        );
        if mode == "x" {
            baseline = words;
        } else {
            assert!(
                words == baseline,
                "{mode} mismatch at {:?}",
                words.iter().zip(&baseline).position(|(a, b)| a != b)
            );
        }
    }
    d.destroy();
    Ok(())
}
