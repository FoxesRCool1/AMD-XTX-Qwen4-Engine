//! Reuse idle prefill storage for exact routed weights. A single worker owns
//! the decoder and fences each submission before the next phase begins.
use super::*;
use std::time::Instant;
mod selection;

const EXPERTS: usize = 256;
const SLOTS: usize = 472;
const PAYLOAD: u64 = SLOTS as u64 * ((416 << 20) / EXPERTS as u64);
const ROW_BYTES: u64 = EXPERTS as u64 * 8;
const REQUIRED: u64 = PAYLOAD + (64 << 10);

pub(super) struct Replica<'g> {
    copy: Commands<'g>,
    // Empty while the matvec recorder owns the directory.
    tables: Vec<(u64, u64)>,
    previous: Option<usize>,
    last_ns: u64,
}

fn eligible(ctx: u32, name: &str, room: u64, mode: Option<&str>) -> bool {
    matches!(ctx, 524288 | 1048576)
        && name.contains("7900 XTX")
        && room >= REQUIRED
        && matches!(mode, None | Some("adaptive"))
}

fn worth_copying(limit: usize, previous: Option<usize>, last_ns: u64) -> bool {
    // At most 0.5 ms of expected savings per confirmed interval, charged
    // against the previous copy time (at least 32 ms) and 2 ms of overhead.
    let intervals = previous
        .unwrap_or(128)
        .min(limit)
        .min(256)
        .saturating_sub(1);
    limit >= 256 && intervals as u64 * 500_000 > last_ns.max(32_000_000).saturating_add(2_000_000)
}

fn invalid() -> gpu::Error {
    gpu::Error::Missing("incompatible host expert layout".into())
}

impl Decoder<'_> {
    /// Called by the text worker after allocating prefill scratch. Preserve
    /// manual placement, including the order of the host layers.
    pub fn configure_expert_replica(&mut self, weights: &DeviceWeights) -> Result<()> {
        let Some(pf) = self.pf.as_ref() else {
            return Ok(());
        };
        let mode = std::env::var_os("CRIMSON_EK");
        if !eligible(
            self.ctx,
            &self.gpu.name,
            pf.buf.size,
            mode.as_deref().map(|m| m.to_str().unwrap_or("")),
        ) || !Self::xtx_prefill_for(&self.gpu.name, pf_max(), pf_batch())
            || self.vision()
            || self.seq_count() != 1
            || !self.kv_q8
            || !self.k.mv.rows_kernels
            || !self.k.mv.shapes.mvr
            || self.replica.is_some()
            || pf.buf.addr.checked_add(REQUIRED).is_none()
        {
            return Ok(());
        }
        let host = self
            .layers
            .iter()
            .filter(|l| l.moe.gu_host || l.moe.down_host)
            .count();
        let Some(masks) = selection::masks(host) else {
            return Ok(());
        };
        match self.configure_table(weights, masks) {
            Err(gpu::Error::Missing(why)) => {
                eprintln!("engine: using original expert addresses ({why})");
                Ok(())
            }
            result => result,
        }
    }

    fn configure_table(&mut self, weights: &DeviceWeights, masks: &[[u64; 4]]) -> Result<()> {
        let pf = self.pf.as_ref().ok_or_else(invalid)?;
        let mut offset = 0u64;
        let mut directory = Vec::new();
        let mut tables = Vec::new();
        let mut copies = Vec::new();
        let mut selected = 0;
        for (i, (l, mask)) in self.layers.iter().zip(masks).enumerate() {
            let w = l.moe;
            if !w.gu_host || !w.down_host {
                return Err(invalid());
            }
            let chosen: [bool; EXPERTS] =
                std::array::from_fn(|id| mask[id / 64] & (1u64 << (id % 64)) != 0);
            selected += chosen.iter().filter(|v| **v).count();
            for (name, mat, ty, size) in [
                ("gate", w.gate, GgmlType::IQ4_XS, 136u64 << 20),
                ("up", w.up, GgmlType::IQ4_XS, 136u64 << 20),
                ("down", w.down, GgmlType::Q4_K, 144u64 << 20),
            ] {
                let t = weights
                    .get(&format!("blk.{i}.ffn_{name}_exps.weight"))
                    .ok_or_else(invalid)?;
                let arena = weights.arenas.get(t.arena).ok_or_else(invalid)?;
                let stride = size / EXPERTS as u64;
                if t.heap != Heap::Host
                    || t.ty != ty
                    || mat.ty != ty
                    || t.bytes != size
                    || mat.stride != stride
                    || t.addr != mat.addr
                    || arena.buffer.addr.checked_add(t.offset) != Some(t.addr)
                    || !t.offset.is_multiple_of(4)
                    || t.addr.checked_add(size).is_none()
                    || t.offset
                        .checked_add(size)
                        .is_none_or(|end| end > arena.buffer.size)
                {
                    return Err(invalid());
                }
                tables.push((
                    mat.addr,
                    pf.buf.addr + PAYLOAD + tables.len() as u64 * ROW_BYTES,
                ));
                for (id, &local) in chosen.iter().enumerate() {
                    let source = id as u64 * stride;
                    let address = if local {
                        let at = offset;
                        offset += stride;
                        copies.push((t.arena, t.offset + source, at, stride));
                        pf.buf.addr + at
                    } else {
                        mat.addr + source
                    };
                    directory.extend_from_slice(&address.to_ne_bytes());
                }
            }
        }
        if selected != SLOTS || offset != PAYLOAD || directory.len() > 65536 {
            return Err(invalid());
        }
        let mut rec = self.gpu.record(false)?;
        rec.barrier();
        for (arena, source, dest, len) in copies {
            rec.copy(&weights.arenas[arena].buffer, source, &pf.buf, dest, len);
        }
        rec.update_words(&pf.buf, PAYLOAD, &directory);
        rec.barrier();

        self.replica = Some(Box::new(Replica {
            copy: rec.finish()?,
            tables,
            previous: None,
            last_ns: 0,
        }));
        eprintln!("engine: {selected} routed experts can reuse prefill scratch during decode");
        Ok(())
    }

    pub(crate) fn expert_answer_length(&mut self, n: usize) {
        if let Some(r) = &mut self.replica {
            r.previous = Some(n);
        }
    }

    pub(crate) fn promote_experts(&mut self, limit: usize) -> Result<()> {
        let Some(r) = &self.replica else {
            return Ok(());
        };
        if r.tables.is_empty()
            || self.awaiting != 0
            || !self.ahead.is_empty()
            || !worth_copying(limit, r.previous, r.last_ns)
        {
            return Ok(());
        }
        #[cfg(feature = "kv-sweep")]
        if self.sweeping() {
            return Ok(());
        }
        let start = Instant::now();
        self.chunk_row_keep()?;
        self.gpu.run(&self.replica.as_ref().unwrap().copy)?;
        self.pf_last = (0, 0);
        self.switch_tables(true)?;
        self.replica.as_mut().unwrap().last_ns =
            start.elapsed().as_nanos().try_into().unwrap_or(u64::MAX);
        Ok(())
    }

    pub(super) fn restore_experts(&mut self) -> Result<()> {
        if !self.k.mv.expert_tables.is_empty() {
            self.switch_tables(false)?;
        }
        Ok(())
    }

    fn swap_tables(&mut self) {
        std::mem::swap(
            &mut self.k.mv.expert_tables,
            &mut self.replica.as_mut().unwrap().tables,
        );
    }

    fn switch_tables(&mut self, local: bool) -> Result<()> {
        debug_assert_eq!(self.k.mv.expert_tables.is_empty(), local);
        self.swap_tables();
        // Invalidate all address-bearing recordings. On failure roll back
        // before any further use. Never let prefill overwrite a live table.
        if let Err(e) = self.rerecord_every() {
            self.swap_tables();
            if matches!(e, gpu::Error::DeviceLost(_)) {
                return Err(e);
            }
            self.rerecord_every()?;
            if !local {
                return Err(e);
            }
            eprintln!("engine: using original expert addresses ({e})");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_measured_profiles_fit() {
        let gpu = "AMD Radeon RX 7900 XTX (RADV NAVI31)";
        for ctx in [524288, 1048576] {
            assert!(eligible(ctx, gpu, REQUIRED, None));
            assert!(!eligible(ctx, gpu, REQUIRED - 1, None));
            assert!(!eligible(ctx, gpu, REQUIRED, Some("fixed")));
            assert!(!eligible(ctx, "RX 7900 XT", REQUIRED, None));
        }
        for ctx in [131072, 262144, 786432] {
            assert!(!eligible(ctx, gpu, REQUIRED, None));
        }
    }

    #[test]
    fn skip_short_or_unprofitable_copies() {
        for n in [26, 41, 68, 128, 255] {
            assert!(!worth_copying(n, None, 0));
        }
        for n in [256, 512, 2048] {
            assert!(worth_copying(n, None, 0));
        }
        assert!(!worth_copying(512, Some(12), 0));
        assert!(!worth_copying(512, Some(69), 0));
        assert!(worth_copying(512, Some(70), 0));
        assert!(!worth_copying(512, Some(512), u64::MAX));
    }

    #[test]
    fn exact_expert_and_directory_budget() {
        for host in 0..=40 {
            let masks = selection::masks(host);
            assert_eq!(masks.is_some(), (7..=9).contains(&host));
            if let Some(m) = masks {
                assert_eq!(m.len(), host);
                let count = m
                    .iter()
                    .flatten()
                    .map(|x| x.count_ones() as usize)
                    .sum::<usize>();
                assert_eq!(count, SLOTS);
                assert_eq!(PAYLOAD, 804257792);
                assert!(PAYLOAD + 3 * host as u64 * ROW_BYTES <= REQUIRED);
            }
        }
    }
}
