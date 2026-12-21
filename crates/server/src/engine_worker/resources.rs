//! Publish the actual allocator totals only for the lifetime of a loaded worker.
//! The counter owns a sysfs path, never a Vulkan handle or an inference lock.
use engine::decode::MemoryReport;
use gpu::{Gpu, Heap};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

pub type Shared = Arc<Mutex<Option<Resources>>>;

pub struct Resources {
    plan: Value,
    used: Box<dyn Fn() -> Option<u64> + Send + Sync>,
    initial: Option<(u64, u64)>,
}

impl Resources {
    pub fn from_load(
        g: &Gpu,
        report: &MemoryReport,
        private: u64,
        width: usize,
        auto_solo: bool,
    ) -> Self {
        let used = g.vram_counter();
        let initial = used().zip(report.budget[Heap::Device as usize].1.map(|b| b.free()));
        let mut pools = json!({});
        for (class, heap, bytes) in &report.rows {
            let name = match heap {
                Heap::Device => "device",
                Heap::Bar => "bar",
                Heap::Host => "host",
            };
            let sum = pools[name][class].as_u64().unwrap_or_default() + bytes;
            pools[name][class] = json!(sum);
        }
        let held = |heap: Heap| {
            let h = report.held[heap as usize].1;
            json!({"bytes":h.bytes,"peak":h.peak})
        };
        let mut plan = json!({
            "schema":1,"hardware":g.name,"driver":g.driver_version,
            "device":held(Heap::Device),"bar":held(Heap::Bar),"host":held(Heap::Host),
            "pools":pools,"side_peak_bytes":private,"device_keep":g.device_keep(),
            "park_bytes_per_position":report.park_per_token
        });
        if auto_solo || std::env::var("CRIMSON_W12").as_deref() == Ok("1") {
            plan["solo_verify_columns"] = json!(width);
        }
        Self {
            plan,
            initial,
            used: Box::new(used),
        }
    }

    pub fn snapshot(&self) -> Value {
        let mut plan = self.plan.clone();
        let used = (self.used)();
        // This estimate may shrink, never increase the driver's load-time budget.
        // Each allocation is still admitted against a fresh budget by the worker.
        plan["vram_used"] = json!(used);
        plan["device_free"] = json!(
            self.initial
                .zip(used)
                .map(|((base, free), now)| free.saturating_sub(now.saturating_sub(base)))
        );
        plan["ram_available"] = json!(gpu::available_ram());
        plan
    }
}
