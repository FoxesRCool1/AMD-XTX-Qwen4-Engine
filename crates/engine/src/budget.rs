//! Pre-upload admission. One snapshot per physical heap. No Vulkan operations in choose().
use crate::{attn, decode, weights};
use gguf::Model;
use gpu::{Gpu, Heap, HeapBudget};
use weights::{Plan, SpillOrder};

/// Allow for driver allocations and page rounding beyond the logical buffers.
pub const DRIVER_SLACK: u64 = 8 << 20;

/// Diagnostic caps deliberately emulate a smaller board. A production XTX
/// stays resident even when a competing allocation makes it too small.
pub fn auto_count(name: &str, cap: Option<u64>, previous: Option<usize>) -> Option<usize> {
    let model = name.split_once(" (").map_or(name, |(model, _)| model);
    if cap.is_none() && model.ends_with("RX 7900 XTX") {
        Some(0)
    } else {
        previous
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Snapshot {
    /// Device, BAR and system heap indices in that order.
    pub indices: [u32; 3],
    pub raw: [HeapBudget; 3],
    pub ram: u64,
    pub cap: Option<u64>,
}

impl Snapshot {
    pub fn read(g: &Gpu, cap: Option<u64>) -> Result<Self, String> {
        let ids = [Heap::Device, Heap::Bar, Heap::Host];
        let mut indices = [0; 3];
        let mut raw = [HeapBudget {
            size: 0,
            budget: 0,
            usage: 0,
        }; 3];
        for (i, h) in ids.into_iter().enumerate() {
            indices[i] = g.heap_index(h).map_err(|e| e.to_string())?;
            raw[i] = match indices[..i].iter().position(|&x| x == indices[i]) {
                Some(first) => raw[first],
                None => g.raw_budget(h).map_err(|e| e.to_string())?,
            };
        }
        let ram = gpu::placement_ram().ok_or("available system RAM unknown")?;
        if g.integrated {
            return Err("budgeted placement requires a discrete GPU".into());
        }
        Ok(Self {
            indices,
            raw,
            ram,
            cap,
        })
    }

    pub fn effective(&self, i: usize) -> HeapBudget {
        self.raw[i].capped(if i == 2 { None } else { self.cap })
    }

    fn validate(&self) -> Result<(), String> {
        let [device, bar, host] = self.indices;
        if device == host || bar == host {
            return Err("budgeted placement requires a separate host heap".into());
        }
        if device == bar {
            let [a, b, _] = self.raw;
            if (a.size, a.budget, a.usage) != (b.size, b.budget, b.usage) {
                return Err("inconsistent snapshots for shared BAR".into());
            }
        }
        for (i, h) in self.raw.iter().enumerate() {
            if h.size == 0 || h.budget > h.size {
                return Err(format!("invalid budget for heap {}", self.indices[i]));
            }
        }
        Ok(())
    }
}

/// Actual decoder layouts. The device total from text_buffers already includes KV and MTP.
#[derive(Clone, Copy, Debug)]
pub struct Runtime {
    pub ctx: u32,
    pub hot: u32,
    pub q8: bool,
    pub seqs: usize,
    /// Zero for text windows without bulk prefill.
    pub chunk: u32,
    pub shortlist: u64,
    pub row: u64,
    pub ple: u64,
    pub reserve: u64,
    pub cache_limit: Option<u64>,
    pub park: u64,
    /// Parameters, streamed tiles and I/O. Scratch is lent by prefill.
    pub vision: Option<(u64, u64, u64)>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Cost {
    pub keep: gpu::DeviceKeep,
    pub decoder: u64,
    pub slots: u32,
    /// Includes both ring planes, pooled keys and the eight raw indexer keys.
    pub kv: u64,
    pub ring_planes: u64,
    pub pooled_keys: u64,
    pub slot_bytes: u64,
    pub host_kv: u64,
    pub prefill: u64,
    pub gather_ram: u64,
    pub bar: u64,
    pub checkpoints: u64,
    pub park_target: u64,
    pub vision_device: u64,
    pub vision_host: u64,
    pub vision_ram: u64,
    pub host_keep: u64,
    pub reserve: u64,
    pub ple: u64,
}

fn aligned(n: u64) -> u64 {
    n.next_multiple_of(gpu::ALIGN)
}

impl Runtime {
    pub fn cost(&self) -> Result<Cost, String> {
        self.cost_with_batch(self.chunk)
    }

    /// The batch replaces the old scratch layout. Charge it and its BAR
    /// staging once, with a single device reserve in Cost::price.
    pub fn cost_with_batch(&self, batch: u32) -> Result<Cost, String> {
        self.cost_on(None, batch)
    }

    /// Match the device-specific scratch that the admitted worker will allocate.
    pub fn cost_on(&self, name: Option<&str>, batch: u32) -> Result<Cost, String> {
        let Self {
            ctx,
            hot,
            q8,
            seqs,
            chunk,
            ..
        } = *self;
        // The sliced indexer needs whole 32768-block slices. The four larger
        // layouts are planning targets, not a list of enabled server modes.
        if !attn::valid_layout(ctx, hot, q8, seqs)
            || ctx < attn::HOT_MIN
            || !hot.is_multiple_of(1024)
            || chunk > decode::PF_MAX
            || !chunk.is_multiple_of(64)
            || chunk > hot
            || !decode::Decoder::batch_fits_ring(chunk, batch, hot)
            || (self.vision.is_some() && (chunk == 0 || seqs > 2))
            || self.shortlist > 248320
            || self.row > 8192
        {
            return Err("invalid context, KV ring, seats, prefill or shortlist geometry".into());
        }
        if decode::compact_prefill()
            && (ctx != 524288
                || !matches!(hot, 61440 | 90112)
                || !q8
                || seqs != 1
                || chunk != 2048
                || self.vision.is_some()
                || !decode::direct_draft(self.shortlist, self.row)
                || !decode::Decoder::xtx_prefill_for(name.unwrap_or(""), chunk, 16384)
                || std::env::var("PF_KV_SWEEP").as_deref() != Ok("pinned")
                || std::env::var("PF_KV_SWEEP_PAGES").is_ok_and(|v| v != "280")
                || std::env::var_os("PF_BATCH_TOK").is_some())
        {
            return Err("compact prefill requires the pinned 512K XTX text profile".into());
        }
        #[cfg(feature = "kv-sweep")]
        decode::Decoder::check_sweep_layout(self).map_err(|e| e.to_string())?;
        let host_kv = decode::resident_host_bytes(ctx, hot, q8, seqs);
        let mut decoder = decode::text_buffers(ctx, hot, q8, seqs).map_err(|e| e.to_string())?
            - host_kv
            - decode::STEP_BYTES
            + if decode::direct_draft(self.shortlist, self.row) {
                0
            } else {
                aligned(self.shortlist * self.row)
            };
        let slots = attn::seq_slots(ctx, hot, seqs);
        let count = 11 * seqs as u64;
        let block = attn::AttnCache::bytes_hot(ctx, q8, hot);
        let slot = attn::AttnCache::slot_bytes(ctx, q8, slots);
        if block.max(slot).max(host_kv / count) > gpu::ARENA_MAX {
            return Err("KV buffer exceeds allocation limit".into());
        }
        let kv = count * block;
        let slot_bytes = count * slot;
        let mut bar = decode::STEP_BYTES + aligned(4 * self.shortlist);
        let mut prefill = 0;
        if chunk > 0 {
            prefill = decode::Decoder::prefill_batch_plan_on(name, ctx, hot, chunk, batch).bytes();
            if prefill > gpu::ARENA_MAX {
                return Err("prefill scratch exceeds allocation limit".into());
            }
            bar += aligned(decode::Decoder::prefill_bar_bytes(batch));
        }
        let mut vision_host = 0;
        let mut vision_device = 0;
        let mut vision_ram = 0;
        if let Some((params, tiles, io)) = self.vision {
            if [params, tiles, io].iter().any(|&v| v > gpu::ARENA_MAX) {
                return Err("projector buffer exceeds allocation limit".into());
            }
            vision_device = aligned(params);
            bar += u64::from(ctx) * 16 * seqs as u64 + aligned(4 * u64::from(chunk));
            vision_host = aligned(tiles) + aligned(io) + u64::from(chunk) * 2048 * 4;
            vision_ram = 512 << 20; // embedding cache
        }
        let available = self
            .cache_limit
            .unwrap_or(u64::MAX)
            .checked_sub(host_kv)
            .ok_or("host cache limit below resident KV")?;
        let checkpoints = decode::checkpoint_capacity(seqs).min(available);
        // The shelf shares the optional host cache limit with checkpoints.
        // Extra handed-over histories and spares must pass cache_room() at runtime.
        let park_target = self.park.min(available - checkpoints);
        if park_target > 1024 << 30 {
            return Err("park budget exceeds 1024 GiB".into());
        }
        decoder = aligned(decoder);
        Ok(Cost {
            keep: gpu::DeviceKeep::default(),
            decoder,
            slots,
            kv,
            ring_planes: count * attn::AttnCache::host_bytes(hot, q8),
            pooled_keys: count * u64::from(ctx / 4) * 256,
            slot_bytes,
            host_kv,
            prefill,
            gather_ram: decode::Decoder::prefill_gather_bytes(batch, seqs),
            bar,
            checkpoints,
            park_target,
            vision_device,
            vision_host,
            vision_ram,
            host_keep: decode::HOST_KEEP,
            reserve: self.reserve,
            ple: self.ple,
        })
    }
}

#[derive(Debug)]
pub struct Admission {
    pub plan: Plan,
    pub layers: Vec<usize>,
    /// Peak including headroom, grouped by physical heap. Shared BAR has zero separate charge.
    pub need: [u64; 3],
    pub system: u64,
    pub cost: Cost,
}

impl Admission {
    /// Recheck the exact selected weights, allowing only optional cache reductions.
    pub fn recheck(self, s: &Snapshot) -> Result<Self, String> {
        let a = self.cost.price(self.plan, self.layers, s)?;
        a.check(s)?;
        Ok(a)
    }

    pub fn check(&self, snapshot: &Snapshot) -> Result<(), String> {
        snapshot.validate()?;
        for (i, name) in ["device", "BAR", "host", "system RAM"].iter().enumerate() {
            let (need, free) = if i == 3 {
                (self.system, snapshot.ram)
            } else {
                (self.need[i], snapshot.effective(i).free())
            };
            if need > free {
                return Err(format!(
                    "{name}: need {need} bytes, free {free}, short {} bytes",
                    need - free
                ));
            }
        }
        Ok(())
    }

    pub fn upload(
        self,
        gpu: &Gpu,
        model: &Model,
    ) -> gpu::Result<(weights::DeviceWeights, weights::LoadReport)> {
        self.upload_cancellable(gpu, model, &|| false)
    }

    pub fn upload_cancellable(
        self,
        gpu: &Gpu,
        model: &Model,
        cancelled: &dyn Fn() -> bool,
    ) -> gpu::Result<(weights::DeviceWeights, weights::LoadReport)> {
        #[cfg(feature = "kv-sweep")]
        {
            crate::decode::Decoder::check_sweep_options()?;
            // price() includes DEVICE_KEEP and charges a shared BAR only once.
            gpu.sweep_budget(self.need[0] - self.cost.keep.bytes() + self.need[1], true)?;
        }
        weights::upload_plan(gpu, model, self.plan, cancelled)
    }
}

impl Cost {
    /// Device bytes beyond the weights. BAR shares the heap only with full ReBAR.
    pub fn device_reserve(&self, shared: bool) -> Result<u64, String> {
        let local = self.decoder + self.prefill + self.vision_device + self.keep.bytes();
        local
            .max(self.reserve)
            .checked_add(if shared { self.bar } else { 0 })
            .and_then(|v| v.checked_add(DRIVER_SLACK))
            .ok_or("device size overflow".into())
    }

    fn price(&self, p: Plan, layers: Vec<usize>, s: &Snapshot) -> Result<Admission, String> {
        let shared = s.indices[0] == s.indices[1];
        let bar = p.bytes(Heap::Bar) + self.bar;
        let reserve = self.device_reserve(shared)?;
        let device = p
            .bytes(Heap::Device)
            .checked_add(if shared { p.bytes(Heap::Bar) } else { 0 })
            .and_then(|n| n.checked_add(reserve))
            .ok_or("device size overflow")?;
        let staging = 2 * weights::STAGING;
        let host_weights = p.bytes(Heap::Host);
        let upload = staging
            .checked_add(self.reserve)
            .ok_or("staging size overflow")?;
        let live = self.host_kv + self.vision_host;
        let tower = if self.vision_host > 0 { staging } else { 0 };
        // The decoder checks HOST_KEEP even for untiered optional buffers.
        // Price whole checkpoint slots first, then use spare room for parking.
        let heap_room = s
            .effective(2)
            .free()
            .saturating_sub(host_weights + live + self.host_keep);
        let ram_room = s
            .ram
            .saturating_sub(self.ple)
            .saturating_sub(self.gather_ram)
            .saturating_sub(host_weights + live + self.vision_ram + self.host_keep);
        let room = heap_room.min(ram_room);
        let slot = decode::checkpoint_capacity(1) / decode::CKPT_SLOTS as u64;
        let mut cost = *self;
        cost.checkpoints = room.min(self.checkpoints) / slot * slot;
        cost.park_target = self.park_target.min(room - cost.checkpoints);
        if cost.park_target < slot {
            cost.park_target = 0;
        }
        let cache = cost.checkpoints + cost.park_target;
        let keep = if self.host_kv > 0 || cache > 0 {
            self.host_keep
        } else {
            0
        };
        let tower_keep = if self.host_kv > 0 { self.host_keep } else { 0 };
        let serving = live + (tower + tower_keep).max(cache + keep);
        let host = host_weights
            .checked_add(upload.max(serving))
            .ok_or("host size overflow")?;
        let system = host_weights
            .checked_add(staging.max(live + tower.max(cache + self.vision_ram + self.gather_ram)))
            .and_then(|v| v.checked_add(self.ple))
            .and_then(|v| v.checked_add(self.host_keep))
            .ok_or("system RAM size overflow")?;
        Ok(Admission {
            plan: p,
            layers,
            need: [device, if shared { 0 } else { bar }, host],
            system,
            cost,
        })
    }
}

mod select;
