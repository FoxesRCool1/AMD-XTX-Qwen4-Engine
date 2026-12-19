//! One prompt boundary, independent of the sampled answer, outstanding tools
//! and the next request's sampling state. The caller owns the persistence policy.
use super::*;

fn ranges(ends: &[u32]) -> Vec<std::ops::Range<usize>> {
    let mut at = 0;
    ends.iter()
        .map(|&end| {
            let start = at;
            at = end as usize;
            start..at
        })
        .collect()
}

impl Session {
    /// The last partial batch changes arithmetic on append. Persist the
    /// nearest settled full batch instead, so Cold::limit can reuse it.
    /// For ordinary requests retain the exact prompt checkpoint.
    pub fn snapshot_boundary(&self, dec: &Decoder, strict: bool) -> Option<(u32, Vec<u32>)> {
        let end = u32::try_from(self.np.checked_sub(1)?).ok()?;
        if !strict {
            return Some((end, vec![]));
        }
        let mut ends = Vec::new();
        let mut at = 0;
        let mut keep = 0;
        let slots = dec.checkpoints();
        for batch in &self.marks.chunks {
            if batch.start != at || batch.is_empty() || batch.end > end as usize {
                break;
            }
            at = batch.end;
            ends.push(at as u32);
            if batch.len() == crate::decode::pf_max() as usize && slots.contains(&(at as u32)) {
                keep = ends.len();
            }
        }
        // Short prompts may only be useful for identical retries.
        if keep == 0 && at == end as usize {
            keep = ends.len();
        }
        ends.truncate(keep);
        Some((*ends.last()?, ends))
    }

    /// Check the persisted partition against the actual incoming cold plan
    /// before importing any state. A gap or a changed last cut is a miss.
    pub fn accepts_snapshot_plan(
        capacity: u32,
        np: usize,
        headers: &[usize],
        n: u32,
        ends: &[u32],
    ) -> bool {
        let headers = header::points(headers, header::min());
        let cold = chunks::Cold {
            chunks: Chunks::new(np, capacity as usize),
            headers: &headers,
        };
        n > 0
            && np <= capacity as usize
            && (n as usize) < np
            && ends.windows(2).all(|p| p[0] < p[1])
            && ends.last() == Some(&n)
            && cold.limit(n as usize, &ranges(ends)) == n as usize
    }

    /// Export a settled checkpoint inside this completed prompt.
    pub fn export_prompt(
        &self,
        dec: &mut Decoder,
        prompt: &[u32],
        span: std::ops::Range<u32>,
        write: impl FnOnce(&[&[u8]], u64) -> bool,
    ) -> Result<bool> {
        if !self.spec
            || self.np != prompt.len()
            || self.fed < self.np
            || !self.seq.starts_with(prompt)
            || span.end as usize >= self.np
        {
            return Ok(false);
        }
        dec.export_snapshot(span, write)
    }

    /// Seed an empty worker or extend the just-verified parent. The reader must verify the model, layout,
    /// exact prompt[..len] and entire payload before returning true. The normal
    /// request path rebuilds its shortlist, suffix index and sampling history.
    pub fn import_prompt(
        &mut self,
        dec: &mut Decoder,
        prompt: &[u32],
        span: std::ops::Range<u32>,
        ends: &[u32],
        read: impl FnOnce(&mut [&mut [u8]]) -> bool,
    ) -> Result<bool> {
        let len = span.end;
        let n = len as usize;
        let parent = span.start as usize;
        let fresh = parent == 0;
        if span.is_empty()
            || !self.shelf.is_empty()
            || (fresh && (self.resident() != 0 || !dec.checkpoints().is_empty()))
            || (!fresh
                && (self.fed != parent
                    || self.np != parent + 1
                    || !self.spec
                    || self.seq.get(..parent) != prompt.get(..parent)
                    || !ranges(ends).starts_with(&self.marks.chunks)))
            || n >= prompt.len()
            || (!ends.is_empty()
                && (ends.first() == Some(&0)
                    || ends.last() != Some(&len)
                    || ends.windows(2).any(|p| p[0] >= p[1])))
            || prompt[..=n].iter().any(|&id| id >= N_VOCAB)
            || !dec.import_snapshot(span, read)?
        {
            return Ok(false);
        }
        // The next tool result can still fall in the same partial batch.
        // Keep its starting checkpoint just as the in-memory path does.
        if !ends.is_empty() {
            allow_host_refusal(dec.checkpoint(len, None))?;
        }
        self.seq = prompt[..=n].to_vec();
        self.marks.chunks = ranges(ends);
        self.spec = true;
        self.fed = n;
        self.np = n + 1;
        Ok(true)
    }
}

#[test]
#[ignore = "needs the GPU"]
fn snapshot_roundtrip() {
    let w = model::Weights::open(gguf::locate::model_path()).unwrap();
    let gpu = gpu::Gpu::new().unwrap();
    let (dw, _) = crate::weights::load(&gpu, &w.model, 1 << 30).unwrap();
    for hot in [131072, 4096] {
        let mut dec = Decoder::with_tier(
            &gpu,
            &dw,
            131072,
            w.cfg.rms_eps,
            w.cfg.rope_freq_base as f32,
            false,
            true,
            hot,
        )
        .unwrap();
        let generate = |dec: &mut Decoder, s: &mut Session, ids: &[u32]| {
            generate_in(
                &w,
                dec,
                s,
                ids,
                None,
                Config {
                    n: 16,
                    depth: Depth::SERVING,
                    params: SampleParams::greedy(),
                    eog: &[],
                    tamper: None,
                    first_logits: true,
                    prompt_window: true,
                    prefill: true,
                    ckpt_every: 2048,
                    ckpt_gen: 0,
                    park: 0,
                    on_tokens: None,
                    cancel: None,
                    round_log: false,
                    suffix: None,
                    images: &[],
                },
            )
            .unwrap()
        };
        let mut s = Session::default();
        // Nonuniform, mid-block and beyond a small ring. Poison every cache
        // before import so missing copies cannot hide behind an old prefix.
        let prompt: Vec<u32> = (0..8704).map(|i| (i * 37 + 5) % 31007).collect();
        let len = (prompt.len() - 1) as u32;
        // Before generation there are no spare checkpoints to reclaim.
        let empty = dec.host_cache_memory().total_bytes;
        dec.set_host_cache_budget(Some(empty)).unwrap();
        assert!(
            !s.import_prompt(&mut dec, &prompt, 0..len, &[], |_| panic!())
                .unwrap()
        );
        dec.set_host_cache_budget(None).unwrap();
        let a = generate(&mut dec, &mut s, &prompt);
        let mut data = vec![];
        let before = dec.host_cache_memory().total_bytes;
        dec.set_host_cache_budget(Some(before)).unwrap();
        assert!(
            !s.export_prompt(&mut dec, &prompt, 0..len, |_, _| panic!())
                .unwrap()
        );
        dec.set_host_cache_budget(None).unwrap();
        assert!(
            s.export_prompt(&mut dec, &prompt, 0..len, |bytes, _| {
                for part in bytes {
                    data.extend_from_slice(part);
                }
                true
            })
            .unwrap()
        );
        assert_eq!(dec.host_cache_memory().total_bytes, before);
        assert!(
            !s.import_prompt(&mut dec, &prompt, 0..len, &[], |_| panic!())
                .unwrap()
        );
        generate(&mut dec, &mut s, &vec![7; prompt.len() + 256]);
        s.clear();
        dec.reset().unwrap();
        let empty = dec.host_cache_memory().total_bytes;
        assert!(
            !s.import_prompt(&mut dec, &prompt, 0..len, &[], |_| false)
                .unwrap()
        );
        assert_eq!(dec.host_cache_memory().total_bytes, empty);
        assert_eq!(s.resident(), 0);
        assert!(
            s.import_prompt(&mut dec, &prompt, 0..len, &[], |buf| {
                let mut src = data.as_slice();
                for part in buf {
                    part.copy_from_slice(&src[..part.len()]);
                    src = &src[part.len()..];
                }
                assert!(src.is_empty());
                true
            })
            .unwrap()
        );
        let b = generate(&mut dec, &mut s, &prompt);
        assert_eq!(b.stats.reused, len as usize);
        assert!(
            a.first_logits.unwrap().iter().map(|x| x.to_bits()).eq(b
                .first_logits
                .unwrap()
                .iter()
                .map(|x| x.to_bits()))
        );
        assert_eq!(a.tokens, b.tokens);
        assert!(!a.drafts.is_empty());
        assert_eq!(a.drafts, b.drafts);
        eprintln!(
            "hot={hot} reused={len} bytes={} tokens={} rounds={}",
            data.len(),
            b.tokens.len(),
            b.drafts.len()
        );
        // A parent ending inside a group of four and a suffix spanning a
        // ring wrap. Compare restored logits and MTP candidates after poisoning.
        s.clear();
        dec.reset().unwrap();
        let mid = 4101u32;
        let initial = &prompt[..=mid as usize];
        generate(&mut dec, &mut s, initial);
        let mut base = Vec::new();
        assert!(
            s.export_prompt(&mut dec, initial, 0..mid, |parts, _| {
                base = parts.concat();
                true
            })
            .unwrap()
        );
        let continued = generate(&mut dec, &mut s, &prompt);
        let mut delta = Vec::new();
        assert!(
            s.export_prompt(&mut dec, &prompt, mid..len, |parts, _| {
                delta = parts.concat();
                true
            })
            .unwrap()
        );
        assert_eq!(
            delta.len() as u64,
            dec.snapshot_range_bytes(mid..len).unwrap()
        );
        assert!(delta.len() < data.len());
        generate(&mut dec, &mut s, &vec![7; prompt.len() + 256]);
        s.clear();
        dec.reset().unwrap();
        let fill = |mut src: &[u8], parts: &mut [&mut [u8]]| {
            for part in parts {
                part.copy_from_slice(&src[..part.len()]);
                src = &src[part.len()..];
            }
            src.is_empty()
        };
        assert!(
            s.import_prompt(&mut dec, &prompt, 0..mid, &[], |dst| fill(&base, dst))
                .unwrap()
        );
        assert!(
            !s.import_prompt(&mut dec, &prompt, mid..len, &[], |dst| {
                for part in dst {
                    part.fill(42);
                }
                false
            })
            .unwrap()
        );
        assert_eq!(s.fed, mid as usize);
        assert!(
            s.import_prompt(&mut dec, &prompt, mid..len, &[], |dst| fill(&delta, dst))
                .unwrap()
        );
        let resumed = generate(&mut dec, &mut s, &prompt);
        assert_eq!(continued.tokens, resumed.tokens);
        assert_eq!(continued.drafts, resumed.drafts);
        assert!(
            continued
                .first_logits
                .unwrap()
                .iter()
                .map(|x| x.to_bits())
                .eq(resumed.first_logits.unwrap().iter().map(|x| x.to_bits()))
        );
        s.destroy(&mut dec);
        dec.destroy();
    }
    dw.free(&gpu);
}

#[test]
fn matching_every_cold_cut_is_required_for_an_append() {
    let pf = crate::decode::pf_max();
    let check = |ends: &[u32]| {
        Session::accepts_snapshot_plan(131072, (pf * 3 + 80) as usize, &[], pf * 2, ends)
    };
    assert!(check(&[pf, 2 * pf]));
    assert!(!check(&[]));
    assert!(!check(&[pf]));
    assert!(!check(&[pf - 1, pf * 2]));
    assert!(!check(&[pf, pf, 2 * pf]));
    assert!(!check(&[pf, 2 * pf, pf, 2 * pf]));
    assert!(!check(&[pf, 2 * pf - 1]));
    assert!(!Session::accepts_snapshot_plan(
        131072,
        2 * pf as usize,
        &[],
        pf * 2,
        &[pf, pf * 2]
    ));
}
