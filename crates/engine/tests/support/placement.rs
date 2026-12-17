//! Same admission code as the server. Inference parity uses a 65,536-cell,
//! one-sequence text profile with no draft shortlist. Full verification covers
//! all MTP weights too. TEST_MTP_WEIGHTS=0 selects the spec-0 serving tensor set.
use engine::budget::{Runtime, Snapshot};
use engine::weights::{self, DeviceWeights, LoadReport, SpillOrder};
use gpu::{Gpu, Heap};

pub fn load(g: &mut Gpu, model: &gguf::Model) -> (DeviceWeights, LoadReport) {
    let env = |name| std::env::var(name).ok();
    let manual = env("TEST_HOST_EXPERT_LAYERS").map(|v| v.parse::<usize>().unwrap());
    let auto = env("TEST_AUTO_HOST_EXPERTS").is_some_and(|v| {
        assert_eq!(v, "1");
        true
    });
    assert!(
        !auto || manual.is_none(),
        "auto conflicts with explicit layer count"
    );
    let cap = env("TEST_VRAM_CAP_MIB").map(|v| {
        v.parse::<u64>()
            .unwrap()
            .checked_mul(1 << 20)
            .filter(|n| *n > 0)
            .unwrap()
    });
    let order = env("TEST_SPILL_ORDER").map(|v| SpillOrder::parse(&v).unwrap());
    let q8 = env("KV_Q8").as_deref() == Some("1");
    let mtp = match env("TEST_MTP_WEIGHTS").as_deref() {
        Some("0") => false,
        Some("1") | None => true,
        _ => panic!("TEST_MTP_WEIGHTS must be 0 or 1"),
    };
    let ctx = 65536;
    let chunk = engine::decode::pf_max();
    // The ordinary parity suite also runs on UMA. Do not send a stock
    // integrated GPU through the discrete-only expert placement planner.
    if g.integrated && !auto && manual.unwrap_or(0) == 0 && cap.is_none() && order.is_none() {
        return weights::load_serving(g, model, 1 << 30, 0, mtp, &|| false).unwrap();
    }
    let order = order.unwrap_or_default();
    let hot = engine::attn::kv_hot(ctx, q8);
    let r = Runtime {
        ctx,
        hot,
        q8,
        seqs: 1,
        chunk,
        shortlist: 0,
        row: 0,
        ple: model.files[model.tensor(weights::HOST_ONLY[0]).unwrap().shard]
            .mmap
            .len() as u64,
        reserve: 1 << 30,
        cache_limit: Some(engine::decode::resident_host_bytes(ctx, hot, q8, 1)),
        park: 0,
        vision: None,
    };
    let snap = Snapshot::read(g, cap).unwrap();
    let count = if auto {
        engine::budget::auto_count(&g.name, cap, None)
    } else {
        Some(manual.unwrap_or(0))
    };
    let a = r
        .cost()
        .unwrap()
        .choose_serving(model, &snap, count, &order, mtp)
        .unwrap();
    let layers = a.layers.clone();
    println!(
        "placement auto={auto} mtp={mtp} layers={layers:?} cap={cap:?} ctx={ctx} q8={q8} chunk={chunk} snapshot={snap:?} peak={:?}",
        a.need
    );
    a.check(&Snapshot::read(g, cap).unwrap()).unwrap();
    g.enable_placement_checks(cap);
    let (w, report) = a.upload(g, model).unwrap();
    assert_eq!(report.tensors, if mtp { 911 } else { 881 });
    assert_eq!(
        w.tensors.iter().filter(|t| t.heap == Heap::Host).count(),
        3 * layers.len()
    );
    for id in layers {
        for tensor in ["gate", "up", "down"] {
            let name = format!("blk.{id}.ffn_{tensor}_exps.weight");
            assert_eq!(w.get(&name).unwrap().heap, Heap::Host);
        }
    }
    println!(
        "actual device={} bar={} host={}",
        report.device_bytes, report.bar_bytes, report.host_bytes
    );
    (w, report)
}
