//! One prompt boundary, independent of the sampled answer, outstanding tools
//! and the next request's sampling state. The caller owns the persistence policy.
use super::*;

impl Session {
    /// Export only an exact, completed prompt and its settled MTP checkpoint.
    /// The last prompt token is always evaluated again for its prediction.
    pub fn export_prompt(
        &self,
        dec: &mut Decoder,
        prompt: &[u32],
        write: impl FnOnce(&[u8]) -> bool,
    ) -> Result<bool> {
        if !self.spec
            || self.np != prompt.len()
            || self.fed < self.np
            || !self.seq.starts_with(prompt)
            || self.np == 0
        {
            return Ok(false);
        }
        dec.export_snapshot((self.np - 1) as u32, write)
    }

    /// Seed an empty worker only. The reader must verify the model, layout,
    /// exact prompt[..len] and entire payload before returning true. The normal
    /// request path rebuilds its shortlist, suffix index and sampling history.
    pub fn import_prompt(
        &mut self,
        dec: &mut Decoder,
        prompt: &[u32],
        len: u32,
        read: impl FnOnce(&mut [u8]) -> bool,
    ) -> Result<bool> {
        let n = len as usize;
        if self.resident() != 0
            || !self.shelf.is_empty()
            || !dec.checkpoints().is_empty()
            || n >= prompt.len()
            || prompt[..=n].iter().any(|&id| id >= N_VOCAB)
            || !dec.import_snapshot(len, read)?
        {
            return Ok(false);
        }
        self.seq = prompt[..=n].to_vec();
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
            !s.import_prompt(&mut dec, &prompt, len, |_| panic!())
                .unwrap()
        );
        dec.set_host_cache_budget(None).unwrap();
        let a = generate(&mut dec, &mut s, &prompt);
        let mut data = vec![];
        let before = dec.host_cache_memory().total_bytes;
        dec.set_host_cache_budget(Some(before)).unwrap();
        assert!(!s.export_prompt(&mut dec, &prompt, |_| panic!()).unwrap());
        dec.set_host_cache_budget(None).unwrap();
        assert!(
            s.export_prompt(&mut dec, &prompt, |bytes| {
                data.extend_from_slice(bytes);
                true
            })
            .unwrap()
        );
        assert_eq!(dec.host_cache_memory().total_bytes, before);
        assert!(
            !s.import_prompt(&mut dec, &prompt, len, |_| panic!())
                .unwrap()
        );
        generate(&mut dec, &mut s, &vec![7; prompt.len() + 256]);
        s.clear();
        dec.reset().unwrap();
        let empty = dec.host_cache_memory().total_bytes;
        assert!(!s.import_prompt(&mut dec, &prompt, len, |_| false).unwrap());
        assert_eq!(dec.host_cache_memory().total_bytes, empty);
        assert_eq!(s.resident(), 0);
        assert!(
            s.import_prompt(&mut dec, &prompt, len, |buf| {
                buf.copy_from_slice(&data);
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
        s.destroy(&mut dec);
        dec.destroy();
    }
    dw.free(&gpu);
}
