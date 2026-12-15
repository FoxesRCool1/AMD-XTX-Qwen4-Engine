//! Optional admission policy. Only load, reload and --print-plan come here.
use super::{Options, failure};
use crate::worker::Failure;
use engine::budget::{Admission, Runtime, Snapshot};
use engine::decode::Decoder;
use engine::weights::{DeviceWeights, SpillOrder};
use gpu::{Gpu, Heap, HeapBudget};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

pub type Report = Arc<Mutex<Value>>;

#[derive(Default)]
pub struct Placement {
    pub auto: bool,
    committed: std::sync::OnceLock<usize>,
    pub cap: Option<u64>,
    pub order: Option<SpillOrder>,
    pub report: Option<Report>,
}

pub(crate) fn configure(
    opt: &mut Options,
    arg: impl Fn(&str) -> Option<String>,
    flag: impl Fn(&str) -> bool,
) -> Result<(), String> {
    opt.host_expert_layers = opt.placement.configure(
        flag("--auto-host-experts"),
        arg("--host-expert-layers"),
        arg("--vram-cap-mib"),
        arg("--spill-order"),
    )?;
    if flag("--heap-snapshot") && !flag("--print-plan")
        || flag("--print-plan") && flag("--print-config")
    {
        return Err("--heap-snapshot needs --print-plan, which excludes --print-config".into());
    }
    if opt.host_expert_layers > 0 {
        eprintln!(
            "amd-engine-server: experimental host experts in {} layers, expect slower inference",
            opt.host_expert_layers
        );
    }
    Ok(())
}

impl Placement {
    pub(crate) fn describe_config(&self, config: &mut Value) {
        if self.enabled() {
            config["auto_host_experts"] = serde_json::json!(self.auto);
            config["vram_cap_bytes"] = serde_json::json!(self.cap);
            if self.auto {
                config["host_expert_layers"] = serde_json::Value::Null;
            }
        }
    }

    pub fn enabled(&self) -> bool {
        self.auto || self.cap.is_some() || self.order.is_some()
    }
    pub fn configure(
        &mut self,
        auto: bool,
        manual: Option<String>,
        cap: Option<String>,
        order: Option<String>,
    ) -> Result<usize, String> {
        if auto && manual.is_some() {
            return Err(
                "use either --auto-host-experts or --host-expert-layers, including zero".into(),
            );
        }
        let count = manual
            .as_deref()
            .unwrap_or("0")
            .parse()
            .ok()
            .filter(|&n| n <= engine::decode::N_LAYER)
            .ok_or("--host-expert-layers: 0 to 40")?;
        self.auto = auto;
        self.cap = cap
            .map(|s| {
                s.parse::<u64>()
                    .ok()
                    .and_then(|n| n.checked_mul(1 << 20))
                    .filter(|&v| v > 0)
                    .ok_or("--vram-cap-mib: positive MiB, must fit in u64 bytes")
            })
            .transpose()?;
        self.order = order.as_deref().map(SpillOrder::parse).transpose()?;
        if self.enabled() {
            self.report = Some(Default::default());
        }
        Ok(count)
    }
}

fn read_snapshot(path: &str, cap: Option<u64>) -> Result<(String, Snapshot), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let num = |field: &Value, k: &str| {
        field[k]
            .as_u64()
            .ok_or_else(|| format!("snapshot requires unsigned {k}"))
    };
    let mut indices = [0; 3];
    let mut raw = [HeapBudget {
        size: 0,
        budget: 0,
        usage: 0,
    }; 3];
    for (i, key) in ["device", "bar", "host"].iter().enumerate() {
        let h = &v[*key];
        indices[i] = u32::try_from(num(h, "index")?).map_err(|_| "invalid heap index")?;
        raw[i] = HeapBudget {
            size: num(h, "size")?,
            budget: num(h, "budget")?,
            usage: num(h, "usage")?,
        };
    }
    Ok((
        v["name"].as_str().ok_or("snapshot requires name")?.into(),
        Snapshot {
            indices,
            raw,
            ram: num(&v, "ram")?,
            cap,
        },
    ))
}

fn describe(name: &str, s: &Snapshot) -> Value {
    let heap = |i: usize| {
        let b = s.raw[i];
        let e = s.effective(i);
        json!({"index":s.indices[i],"size":b.size,"budget":b.budget,"usage":b.usage,
            "effective_budget":e.budget,"free":e.free()})
    };
    json!({"name":name,"device":heap(0),"bar":heap(1),"host":heap(2),
           "ram":s.ram,"cap_bytes":s.cap})
}

fn runtime(
    w: &model::Weights,
    opt: &Options,
    special: &[u32],
    chunk: u32,
) -> Result<Runtime, String> {
    let shortlist = if opt.depth.drafts() > 0 && opt.shortlist > 0 {
        let ids = engine::spec::shortlist_ids(special, opt.shortlist);
        let ring = engine::spec::SHORTLIST_RING;
        Decoder::shortlist_static_len(&ids, ring).map_err(|e| e.to_string())? as u64
            + u64::from(ring)
    } else {
        0
    };
    let vision = if let Some(v) = &opt.vision {
        let m = model::gguf::Model::open(&v.mmproj).map_err(|e| e.to_string())?;
        let cfg = vision::Config::from_gguf(&m).map_err(|e| e.to_string())?;
        Some(engine::vit::stream_buffers(&m, &cfg, v.max_tokens))
    } else {
        None
    };
    Ok(Runtime {
        ctx: opt.ctx,
        hot: opt.hot,
        q8: opt.kv_q8,
        seqs: opt.seqs,
        chunk,
        shortlist,
        row: w.output.ty().row_bytes(2048),
        ple: w.ngram.mapped_bytes,
        reserve: opt.reserve,
        cache_limit: opt.host_cache_budget,
        park: if opt.park == 0 { 0 } else { opt.park_budget },
        vision,
    })
}

fn select(
    w: &model::Weights,
    opt: &Options,
    special: &[u32],
    name: &str,
    s: &Snapshot,
) -> (Result<Admission, String>, Value) {
    let chunk = if gpu::window_prefill() {
        0
    } else {
        Decoder::preferred_chunk(name)
    };
    let mut report = json!({"snapshot":describe(name,s),"automatic":opt.placement.auto,
        "ctx":opt.ctx,"hot":opt.hot,"kv":if opt.kv_q8 {"q8"} else {"f16"},"seqs":opt.seqs,
        "spec":opt.depth.drafts(),"mtp_weights":opt.depth.drafts()>0,"expert_cache_bytes":0,"chunk":chunk});
    let result = (|| {
        let mut r = runtime(w, opt, special, chunk)?;
        let order = opt.placement.order.clone().unwrap_or_default();
        let count = if opt.placement.auto {
            engine::budget::auto_count(name, s.cap, opt.placement.committed.get().copied())
        } else {
            Some(opt.host_expert_layers)
        };
        let choose = |r: &Runtime| {
            r.cost()?
                .choose_serving(&w.model, s, count, &order, opt.depth.drafts() > 0)
        };
        let mut a = choose(&r);
        // Prefer no extra spill over an automatic promotion to 2048.
        if chunk == 2048
            && Decoder::prefill_chunk().is_none()
            && !a.as_ref().is_ok_and(|p| p.layers.is_empty())
        {
            r.chunk = 1024;
            let small = choose(&r);
            if small.as_ref().is_ok_and(|p| {
                a.as_ref()
                    .is_ok_and(|big| p.layers.len() < big.layers.len())
                    || a.is_err()
            }) {
                report["chunk"] = json!(1024);
                a = small;
            }
        }
        let a = a?;
        describe_cost(&mut report, &a, r.park, r.cache_limit);
        Ok(a)
    })();
    report["fits"] = json!(result.is_ok());
    if let Err(e) = &result {
        report["error"] = json!(e);
    }
    (result, report)
}

fn describe_cost(report: &mut Value, a: &Admission, park: u64, cache_limit: Option<u64>) {
    let c = &a.cost;
    report["layers"] = json!(a.layers);
    report["tensors"] = json!(a.plan.placements.len());
    report["weights"] = json!({"device":a.plan.bytes(Heap::Device),"bar":a.plan.bytes(Heap::Bar),
            "host":a.plan.bytes(Heap::Host)});
    report["need"] = json!({"device":a.need[0],"bar":a.need[1],"host":a.need[2],"ram":a.system});
    report["buffers"] = json!({"decoder_including_kv":c.decoder,"kv":c.kv,"slot_bytes":c.slot_bytes,
            "slots_per_cache":c.slots,"host_kv":c.host_kv,"prefill":c.prefill,"bar":c.bar,
            "checkpoints":c.checkpoints,"park_limit":park,"park_target":c.park_target,"host_cache_limit":cache_limit,
            "ple_mapping":c.ple,"staging":2*engine::weights::STAGING,"vision_device":c.vision_device,
            "vision_host":c.vision_host,"vision_ram":c.vision_ram,"device_keep":gpu::DEVICE_KEEP,
            "driver_slack":engine::budget::DRIVER_SLACK,"cache_target":c.host_kv+c.checkpoints+c.park_target,
            "weight_reserve":c.reserve,"system_keep":c.host_keep});
}

pub fn print(
    w: &model::Weights,
    opt: &Options,
    special: &[u32],
    file: Option<String>,
) -> Result<(), String> {
    let (name, s) = if let Some(path) = file {
        read_snapshot(&path, opt.placement.cap)?
    } else {
        let g = Gpu::new().map_err(|e| e.to_string())?;
        (g.name.clone(), Snapshot::read(&g, opt.placement.cap)?)
    };
    let (result, mut report) = select(w, opt, special, &name, &s);
    report["placement_order"] = json!(opt.placement.order.clone().unwrap_or_default().layers(40));
    println!("{report}");
    result.map(|_| ())
}

pub(super) struct Setup {
    pub chunk: Option<u32>,
    pub cache: Option<u64>,
    pub park: u64,
    plan: Option<(usize, Value)>,
}

impl Setup {
    /// A failed decoder, shortlist, prefill or tower must not pin the next attempt.
    pub fn commit(self, placement: &Placement) {
        if let Some((count, report)) = self.plan {
            if placement.auto {
                let _ = placement.committed.set(count);
            }
            if let Some(slot) = &placement.report {
                *slot.lock().unwrap() = report;
            }
        }
    }
}

pub(super) fn load(
    g: &mut Gpu,
    w: &model::Weights,
    opt: &Options,
    special: &[u32],
    cancelled: &dyn Fn() -> bool,
) -> Result<(DeviceWeights, Setup), Failure> {
    if !opt.placement.enabled() {
        super::uma::check(g, w, opt, special)?;
        let (dw, _) = engine::weights::load_serving(
            g,
            &w.model,
            opt.reserve,
            opt.host_expert_layers,
            opt.depth.drafts() > 0,
            cancelled,
        )
        .map_err(failure)?;
        return Ok((
            dw,
            Setup {
                chunk: None,
                cache: opt.host_cache_budget,
                park: opt.park_budget,
                plan: None,
            },
        ));
    }
    let snapshot = || Snapshot::read(g, opt.placement.cap).map_err(Failure::Unavailable);
    let s = snapshot()?;
    let (result, mut report) = select(w, opt, special, &g.name, &s);
    let a = result.map_err(|e| {
        eprintln!("engine: placement {report}");
        Failure::Unavailable(e)
    })?;
    let now = snapshot()?;
    if now.indices != s.indices {
        return Err(Failure::Unavailable("heap layout changed".into()));
    }
    let a = a.recheck(&now).map_err(Failure::Unavailable)?;
    let park = if opt.park == 0 { 0 } else { opt.park_budget };
    describe_cost(&mut report, &a, park, opt.host_cache_budget);
    report["snapshot"] = describe(&g.name, &now);
    eprintln!("engine: placement {report}");
    g.enable_placement_checks(opt.placement.cap);
    let setup = Setup {
        chunk: Some(report["chunk"].as_u64().unwrap() as u32),
        park: a.cost.park_target,
        cache: Some(a.cost.host_kv + a.cost.checkpoints + a.cost.park_target),
        plan: Some((a.layers.len(), report)),
    };
    let (dw, r) = a
        .upload_cancellable(g, &w.model, cancelled)
        .map_err(failure)?;
    eprintln!(
        "engine: placed {} tensors device={} bar={} host={}",
        r.tensors, r.device_bytes, r.bar_bytes, r.host_bytes
    );
    Ok((dw, setup))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_complete_load_commits_the_automatic_count() {
        let mut placement = Placement::default();
        placement.configure(true, None, None, None).unwrap();
        let setup = |count| Setup {
            chunk: Some(1024),
            cache: Some(0),
            park: 0,
            plan: Some((count, json!({"layers": [0,1]}))),
        };
        drop(setup(20));
        assert_eq!(placement.committed.get(), None);
        let report = placement.report.as_ref().unwrap();
        assert!(report.lock().unwrap().is_null());
        setup(2).commit(&placement);
        assert_eq!(placement.committed.get(), Some(&2));
        assert_eq!(report.lock().unwrap()["layers"], json!([0, 1]));
    }

    #[test]
    fn explicit_zero_conflicts_and_mib_cannot_wrap() {
        let config = |auto, n: Option<&str>, cap: Option<&str>| {
            Placement::default().configure(auto, n.map(str::to_owned), cap.map(str::to_owned), None)
        };
        assert_eq!(config(false, None, None), Ok(0));
        for n in 0..=40 {
            assert_eq!(config(false, Some(&n.to_string()), None), Ok(n));
            assert!(config(true, Some(&n.to_string()), None).is_err());
        }
        for n in ["41", "-1", "no", "0.1"] {
            assert!(config(false, Some(n), None).is_err());
        }
        for cap in ["0", "-1", "", "17592186044416", "18446744073709551615"] {
            assert!(config(true, None, Some(cap)).is_err());
        }
        assert!(config(true, None, Some("17592186044415")).is_ok());
    }
}
