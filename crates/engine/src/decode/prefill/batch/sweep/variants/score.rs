//! Replay the first real chunk at attention 39. The PLE input has already
//! been consumed. Read packed queries and ordered IDs after the batch fence.
use super::*;
use crate::attn::AttnKernels;

const IQ: u64 = PAGE as u64 * 512 * 4;
const IDS: u64 = PAGE as u64 * attn::SEL_COL_BYTES;
const SCORE: u64 = ATT_ROUND as u64 * CTX as u64;
const OFFSET: u64 = 4096;

pub(in crate::decode::prefill) fn capture(r: &mut Recorder, pf: &Prefill, s: &AttnS) {
    assert_eq!(pf.score_mm, Some(true));
    assert!(OFFSET + IQ + IDS <= pf.ple_emb.size);
    r.barrier();
    r.copy(&pf.buf, s.iq - pf.buf.addr, &pf.ple_emb, OFFSET, IQ);
    r.copy(&pf.buf, s.sel - pf.buf.addr, &pf.ple_emb, OFFSET + IQ, IDS);
    r.barrier();
}

fn ordered(bytes: &[u8]) -> Vec<u32> {
    let mut ids = Vec::new();
    for row in bytes.chunks_exact(attn::SEL_COL_BYTES as usize) {
        let n = u32::from_le_bytes(row[2048..2052].try_into().unwrap());
        assert!(n <= TOP_BLOCKS);
        ids.push(n);
        ids.extend(
            row[..4 * n as usize]
                .chunks_exact(4)
                .map(|w| u32::from_le_bytes(w.try_into().unwrap())),
        );
    }
    ids
}

pub(super) fn compare(d: &Decoder, pf: &Prefill, pos: u32) -> Result<()> {
    let g = d.gpu;
    let (pool, at) = d.sweep_index(IA).unwrap();
    let (s, bytes) = attn_s(pf.a.fam, PAGE.into(), CTX, true);
    assert!(bytes <= pf.a.fam_bytes && s.score + SCORE <= s.q);
    let mut ids = vec![0; IDS as usize];
    g.download(&pf.ple_emb, OFFSET + IQ, &mut ids)?;
    let expected = ordered(&ids);
    g.once(|r| {
        r.copy(&pf.ple_emb, OFFSET, &pf.buf, s.iq - pf.buf.addr, IQ);
        r.barrier();
    })?;
    let make = |k: &Kernel, kt: u32| {
        let mut r = g.record_span()?;
        for b in 0..PAGE / ATT_ROUND {
            let step = pf.a.rounds + 16 * u64::from(b);
            let col = u64::from(b * ATT_ROUND);
            let sel = s.sel + col * attn::SEL_COL_BYTES;
            AttnKernels::record_score_mm_k(
                &mut r,
                k,
                kt,
                step,
                s.iq + col * 512 * 4,
                pool.addr + at,
                s.score,
                CTX / 4,
                (pos + (b + 1) * ATT_ROUND) / 4,
                ATT_ROUND,
            );
            r.barrier();
            d.k.attn
                .record_topk_tier(&mut r, step, s.score, sel, sel + 2048, CTX / 4, ATT_ROUND);
            r.barrier();
        }
        r.finish()
    };
    let inspect = |k: &Kernel, kt: u32| -> Result<Vec<u8>> {
        // Preserve the entire final score tile, including masked canaries,
        // before any selection algorithm can reuse it as scratch.
        g.once(|r| {
            r.fill(&pf.buf, s.score - pf.buf.addr, SCORE, 0xdeadbeef);
            r.barrier();
            let step = pf.a.rounds + 16 * u64::from(PAGE / ATT_ROUND - 1);
            let iq = s.iq + u64::from(PAGE - ATT_ROUND) * 512 * 4;
            AttnKernels::record_score_mm_k(
                r,
                k,
                kt,
                step,
                iq,
                pool.addr + at,
                s.score,
                CTX / 4,
                (pos + PAGE) / 4,
                ATT_ROUND,
            );
            r.barrier();
        })?;
        let mut score = vec![0; SCORE as usize];
        g.download(&pf.buf, s.score - pf.buf.addr, &mut score)?;
        Ok(score)
    };
    let k = AttnKernels::score_mm_kernel(g, true, 1)?;
    let control = make(&k, 1)?;
    let score = inspect(&k, 1)?;
    for kt in [2, 4] {
        let alt = AttnKernels::score_mm_kernel(g, true, kt)?;
        let candidate = make(&alt, kt)?;
        assert!(
            score == inspect(&alt, kt)?,
            "score mismatch pos={pos} kt={kt}"
        );
        for rep in 0..9 {
            let mut times = [0.; 2];
            for index in [rep % 2, 1 - rep % 2] {
                let cmd = if index == 0 { &control } else { &candidate };
                times[index] = g.run(cmd)?.unwrap().total_us;
                if rep == 0 || rep == 8 {
                    g.download(&pf.buf, s.sel - pf.buf.addr, &mut ids)?;
                    assert!(
                        ordered(&ids) == expected,
                        "selection mismatch pos={pos} kt={kt}"
                    );
                }
            }
            if rep >= 2 {
                println!(
                    "layer_time pos={pos} layer=39 kind=score wg={kt} rep={rep} a={} b={}",
                    times[0], times[1]
                );
            }
        }
        println!(
            "verified pos={pos} kt={kt} score_bytes={SCORE} ids={}",
            expected.len() - PAGE as usize
        );
        drop(candidate);
        g.destroy_kernel(alt);
    }
    drop(control);
    g.destroy_kernel(k);
    Ok(())
}
