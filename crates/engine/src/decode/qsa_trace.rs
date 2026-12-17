//! LQ3. Capture the post-RoPE Q, shader index scores and actual block IDs while
//! scratch is still live. The regular top-k reads scores. Sliced top-k destroys
//! them, so refuse that configuration instead of reporting stale candidates.
use super::*;

const Q: u64 = 4096 * 4;
const SEL: u64 = (512 + 4) * 4;
const LAYERS: u64 = 10;

pub(super) struct Dump {
    pub(super) buf: Buffer,
    start: u32,
    cap: u32,
    scores: u64,
}

/// One query in one of the ten trunk attention layers.
pub struct Observation {
    pub query: Vec<f32>,
    pub scores: Vec<f32>,
    pub blocks: Vec<u32>,
}

impl Dump {
    pub(super) fn step(&self, r: &mut Recorder<'_>, src: &Buffer, layer: usize, s: &AttnScratch) {
        self.copy(r, src, layer, None, 1, s.q, s.score, s.sel);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn copy(
        &self,
        r: &mut Recorder<'_>,
        src: &Buffer,
        layer: usize,
        first: Option<u32>,
        cols: u32,
        q: u64,
        score: u64,
        sel: u64,
    ) {
        let (skip, out) = match first {
            None => (0, 0), // the plain step always reuses column zero
            Some(p) => (self.start.saturating_sub(p), p.saturating_sub(self.start)),
        };
        if skip >= cols || out >= self.cap {
            return;
        }
        let count = (cols - skip).min(self.cap - out);
        let plane = self.cap as u64;
        let mut offset = layer as u64 * plane * (Q + self.scores + SEL);
        for (addr, stride) in [(q, Q), (score, self.scores), (sel, SEL)] {
            r.copy(
                src,
                addr - src.addr + skip as u64 * stride,
                &self.buf,
                offset + out as u64 * stride,
                count as u64 * stride,
            );
            offset += plane * stride;
        }
        r.barrier();
    }
}

impl Decoder<'_> {
    /// Reserve a bounded host window once, and move it before each prefill.
    /// This diagnostic only supports the single-sequence, resident Q8 path.
    pub fn trace_qsa(&mut self, start: u32, columns: u32) -> Result<()> {
        assert!((1..=128).contains(&columns));
        assert!(self.ctx <= 131072 && start + columns <= self.ctx);
        if let Some(d) = &mut self.qsa {
            assert_eq!(columns, d.cap);
            d.start = start;
            return Ok(());
        }
        let scores = self.ctx as u64; // ctx / 4 blocks × 4 bytes
        let buf = self
            .gpu
            .buffer(Heap::Host, LAYERS * columns as u64 * (Q + scores + SEL))?;
        self.qsa = Some(Dump {
            buf,
            start,
            cap: columns,
            scores,
        });
        self.rerecord()
    }

    /// Read only the visible closed blocks. Incomplete trailing cells are
    /// implicitly attended and have no indexer score.
    pub fn qsa_observation(&self, layer: usize, pos: u32, prefill: bool) -> Result<Observation> {
        let d = self.qsa.as_ref().unwrap();
        let col = if prefill {
            pos.checked_sub(d.start).unwrap()
        } else {
            0
        };
        assert!(col < d.cap && layer < 10 && pos < self.ctx);
        let visible = (pos + 1) as usize / 4;
        let mut offset = layer as u64 * d.cap as u64 * (Q + d.scores + SEL);
        let mut read = |stride: u64, n: usize| -> Result<Vec<u32>> {
            let mut raw = vec![0u8; 4 * n];
            self.gpu
                .download(&d.buf, offset + col as u64 * stride, &mut raw)?;
            offset += d.cap as u64 * stride;
            Ok(raw
                .chunks_exact(4)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
                .collect())
        };
        let query = read(Q, 4096)?.into_iter().map(f32::from_bits).collect();
        let scores = read(d.scores, visible)?
            .into_iter()
            .map(f32::from_bits)
            .collect();
        let mut blocks = read(SEL, 513)?;
        let n = blocks.pop().unwrap() as usize;
        assert_eq!(n, 512.min(visible));
        blocks.truncate(n);
        assert!(
            blocks.windows(2).all(|p| p[0] < p[1])
                && blocks.iter().all(|&b| (b as usize) < visible)
        );
        Ok(Observation {
            query,
            scores,
            blocks,
        })
    }
}
