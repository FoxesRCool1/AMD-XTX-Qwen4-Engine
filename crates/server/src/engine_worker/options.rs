//! How the engine thread is set up.

use crate::tower::VisionOptions;
use engine::spec;
use std::time::Duration;

pub struct Options {
    /// Last load hit the device or host budget. Cleared on the next successful load.
    pub(crate) load_refused: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(crate) shutdown: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(crate) snapshot: Option<super::snapshot::Snapshot>,
    pub resources: crate::engine_worker::resources::Shared,
    pub worker_epoch: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub chunk: std::sync::Arc<std::sync::atomic::AtomicU32>,
    pub batch: std::sync::Arc<std::sync::atomic::AtomicU32>,
    /// Cells of a sequence: up to 131072 on the card or more (tiered K/V cache) — with several resident
    /// sequences what each of them has (`engine::decode::seq_room`).
    pub ctx: u32,
    /// Cells per K/V plane on the card (`ctx`, or the ring of a tiered cache).
    pub hot: u32,
    /// Resident sequences (TODO MA2): conversations kept on the card side by side; 1 = one, the
    /// others wait in host memory.
    pub seqs: usize,
    /// Q8_0 K/V cells (the serving format at 131072) instead of F16.
    pub kv_q8: bool,
    /// MTP drafts per round (0 = no speculation) and the margin gate of the second draft.
    pub depth: spec::Depth,
    /// Try the XTX solo profile at load time, after mandatory allocations.
    pub(crate) auto_solo: bool,
    /// Suffix drafts (TODO C3 / C4); `None` = off.
    pub suffix: Option<spec::suffix::SuffixPolicy>,
    /// Static draft-head shortlist size (0 = full head) on top of a ring of 8,192 recent tokens.
    pub shortlist: usize,
    /// Free the card after this long without a request (`None` = keep the model loaded).
    pub idle: Option<Duration>,
    /// Load the model when the thread starts instead of with the first request (TODO TT5): that
    /// request then does not wait for the load. A load the card refuses is reported and tried again
    /// by the first request.
    pub preload: bool,
    /// Bytes that must stay free in each heap on top of the weights when loading.
    pub reserve: u64,
    /// Number of parked conversations and their shared byte budget.
    pub park: usize,
    pub park_budget: u64,
    /// All host KV and checkpoint buffers, including spares and temporary overlap.
    pub host_cache_budget: Option<u64>,
    /// Number of trunk blocks with routed experts in host memory.
    pub host_expert_layers: usize,
    pub placement: super::placement::Placement,
    /// Append one JSON line per generation round to this file (TODO B6); `None` = off.
    pub round_log: Option<std::path::PathBuf>,
    /// Parity tests only: the token IDs of every answer, which are its text.
    pub token_log: Option<std::path::PathBuf>,
    pub(crate) test_schedule: bool,
    /// Image input (TODO V7): the mmproj file; `None` = text only, nothing of vision is built.
    pub vision: Option<VisionOptions>,
    /// `<|im_start|>` and the token of the role `system` behind it: where a prompt's system part ends,
    /// a checkpoint is kept ([`super::marks::header_marks`], TODO DC9 / TT1); `None` = unknown.
    pub turn_start: Option<u32>,
    pub system_role: Option<u32>,
}

impl Options {
    pub(crate) fn describe_sequences(&self, out: &mut serde_json::Value) {
        use serde_json::json;
        out["seq_ctx"] = json!(self.ctx);
        out["total_ctx"] = json!(u64::from(self.ctx) * self.seqs as u64);
        out["max_decode_width"] = json!(self.seqs.min(2));
        out["experimental_seqs"] = json!(self.seqs > 2);
    }

    pub(crate) fn side_enabled(&self) -> bool {
        self.seqs == 1
            && self.kv_q8
            && self.vision.is_none()
            && std::env::var("AMD_H20_SIDE").as_deref() == Ok("1")
    }

    pub(crate) fn solo_candidate(&self) -> bool {
        self.seqs == 1
            && self.kv_q8
            && self.ctx <= 262144
            && self.host_expert_layers == 0
            && !self.placement.enabled()
            && self.vision.is_none()
            && !self.side_enabled()
            && self.depth == spec::Depth::SERVING
            && self.suffix.is_some_and(|s| s.marks.is_some())
    }

    pub(super) fn request_depth(&self, side: bool, wide: bool, stops: bool) -> spec::Depth {
        if side {
            spec::Depth::Off
        } else if wide && !stops {
            spec::Depth::XTX_SOLO
        } else {
            self.depth
        }
    }

    /// The measured serving configuration (TODO 6.6 / 7.7): 131072 cells in Q8_0, depth 2 with the
    /// margin gate 0.5 / 1, shortlist 40,960.
    pub fn serving() -> Options {
        Options {
            snapshot: None,
            shutdown: Default::default(),
            chunk: Default::default(),
            batch: Default::default(),
            resources: Default::default(),
            worker_epoch: Default::default(),
            load_refused: Default::default(),
            ctx: 131072,
            hot: engine::attn::kv_hot(131072, true),
            seqs: 1,
            kv_q8: true,
            depth: spec::Depth::SERVING,
            auto_solo: false,
            suffix: None,
            shortlist: 40960,
            idle: None,
            preload: false,
            reserve: 1 << 30,
            park: spec::Config::PARK,
            park_budget: spec::Config::PARK_BUDGET,
            host_cache_budget: None,
            host_expert_layers: 0,
            placement: Default::default(),
            round_log: None,
            token_log: None,
            test_schedule: false,
            vision: None,
            turn_start: None,
            system_role: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spec::Depth;

    #[test]
    fn auto_depth_requires_a_wide_window_and_keeps_stop_accounting() {
        let options = Options::serving();
        assert_eq!(options.request_depth(false, true, false), Depth::XTX_SOLO);
        assert_eq!(options.request_depth(false, true, true), Depth::SERVING);
        assert_eq!(options.request_depth(false, false, false), Depth::SERVING);
        assert_eq!(options.request_depth(true, true, false), Depth::Off);
    }

    #[test]
    fn incompatible_profiles_keep_their_decoder() {
        let mut opt = Options::serving();
        assert!(!opt.solo_candidate());
        opt.suffix = Some(spec::suffix::SuffixPolicy::auto([1, 2, 3, 4]));
        assert_eq!(opt.solo_candidate(), !opt.side_enabled());
        opt.seqs = 2;
        assert!(!opt.solo_candidate());
        opt.seqs = 1;
        opt.kv_q8 = false;
        assert!(!opt.solo_candidate());
        opt.kv_q8 = true;
        opt.ctx = 524288;
        assert!(!opt.solo_candidate());
        opt.ctx = 131072;
        opt.host_expert_layers = 2;
        assert!(!opt.solo_candidate());
        opt.host_expert_layers = 0;
        opt.depth = Depth::Off;
        assert!(!opt.solo_candidate());
    }
}
