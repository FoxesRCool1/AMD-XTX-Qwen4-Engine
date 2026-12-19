//! CPU-02 through CPU-07. The offline runner requires both stock shards.
use engine::budget::{Runtime, Snapshot};
use engine::weights::{self, SpillOrder};
use gpu::{Heap, HeapBudget};

const GIB: u64 = 1 << 30;
fn heap(gib: u64) -> HeapBudget {
    HeapBudget {
        size: gib * GIB,
        budget: gib * GIB,
        usage: 0,
    }
}
fn snapshot(shared: bool) -> Snapshot {
    Snapshot {
        indices: [0, u32::from(!shared), 2],
        raw: [heap(24), heap(if shared { 24 } else { 1 }), heap(32)],
        ram: 60 * GIB,
        cap: None,
    }
}
fn profile() -> Runtime {
    Runtime {
        ctx: 65536,
        hot: 65536,
        q8: true,
        seqs: 1,
        chunk: 1024,
        shortlist: 0,
        row: 0,
        ple: 11_520_258_240,
        reserve: GIB,
        cache_limit: None,
        park: 4 * GIB,
        vision: None,
    }
}
fn model() -> Option<gguf::Model> {
    if gguf::locate::model().is_none() {
        assert!(
            std::env::var_os("RDNA3_REQUIRE_MODEL").is_none(),
            "missing shards"
        );
        eprintln!("missing shards, skipped");
        return None;
    }
    Some(gguf::Model::open(gguf::locate::model_path()).unwrap())
}

#[test]
fn permutations_move_only_complete_triples() {
    let Some(m) = model() else { return };
    let order = SpillOrder::parse(
        &(0..40)
            .rev()
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(","),
    )
    .unwrap();
    for bar in [true, false] {
        assert_eq!(order.plan(&m, bar, 0), weights::plan_with(&m, bar));
        for n in 0..=40 {
            let p = order.plan(&m, bar, n);
            let mut seen = std::collections::HashSet::new();
            let mut ends = vec![0; p.arenas.len()];
            let mut triples = [0; 40];
            assert_eq!(p.placements.len(), 911);
            for t in p.placements {
                assert!(seen.insert(t.tensor));
                let (h, size) = p.arenas[t.arena];
                assert_eq!(t.heap, h);
                assert!(size <= gpu::ARENA_MAX && size % 256 == 0 && t.offset % 256 == 0);
                assert!(ends[t.arena] <= t.offset);
                ends[t.arena] = t.offset + t.bytes;
                assert!(ends[t.arena] <= size);
                let name = &m.tensors()[t.tensor].name;
                if h == Heap::Host {
                    let parts: Vec<_> = name.split('.').collect();
                    assert_eq!(parts[0], "blk");
                    let id = parts[1].parse::<usize>().unwrap();
                    assert!(id >= 40 - n && id < 40);
                    assert!(matches!(
                        parts[2],
                        "ffn_up_exps" | "ffn_down_exps" | "ffn_gate_exps"
                    ));
                    triples[id] += 1;
                }
            }
            assert!(triples[40 - n..].iter().all(|&n| n == 3));
        }
    }
    for bad in ["", "41", "0,0", "0,1", "x", "-1"] {
        assert!(SpillOrder::parse(bad).is_err());
    }
}
#[test]
fn every_spill_boundary() {
    let Some(m) = model() else { return };
    let cost = profile().cost().unwrap();
    let order = SpillOrder::default();
    for shared in [true, false] {
        let full = snapshot(shared);
        for n in 0..=40 {
            let a = cost.choose(&m, &full, Some(n), &order).unwrap();
            let raw = a.plan.bytes(Heap::Device)
                + if shared {
                    a.plan.bytes(Heap::Bar) + cost.bar
                } else {
                    0
                };
            assert_eq!(
                a.need[0],
                raw + (cost.decoder + cost.prefill + gpu::DEVICE_KEEP).max(GIB)
                    + engine::budget::DRIVER_SLACK
            );
            for size in [16, 20, 24] {
                for free in [a.need[0] - 1, a.need[0], a.need[0] + 1] {
                    if free > size * GIB {
                        continue;
                    }
                    let mut s = full;
                    s.raw[0] = heap(size);
                    s.raw[0].usage = size * GIB - free;
                    if shared {
                        s.raw[1] = s.raw[0];
                    }
                    assert_eq!(a.check(&s).is_ok(), free >= a.need[0]);
                    let auto = cost.choose(&m, &s, None, &order);
                    let expected = n + usize::from(free < a.need[0]);
                    if expected > 40 {
                        assert!(auto.is_err());
                    } else {
                        assert_eq!(auto.unwrap().layers.len(), expected);
                    }
                }
            }
        }
        assert!(cost.choose(&m, &full, Some(41), &order).is_err());
    }
    let mut s = snapshot(false);
    s.raw[1].budget = cost.bar;
    let a = cost.choose(&m, &s, None, &order).unwrap();
    assert_eq!(a.plan.bytes(Heap::Bar), 0);
    s.raw[1].budget -= 1;
    assert!(
        cost.choose(&m, &s, None, &order)
            .unwrap_err()
            .contains("BAR")
    );
}
#[test]
fn physical_cap_and_missing_budget() {
    let Some(m) = model() else { return };
    let c = profile().cost().unwrap();
    let order = SpillOrder::default();
    for cap in [
        None,
        Some(24 * GIB),
        Some(25 * GIB),
        Some(20 * GIB),
        Some(16 * GIB),
    ] {
        let mut s = snapshot(true);
        s.cap = cap;
        assert_eq!(s.effective(0).free(), cap.unwrap_or(24 * GIB).min(24 * GIB));
        assert_eq!(s.effective(2).free(), 32 * GIB);
        let a = c.choose(&m, &s, None, &order).unwrap();
        assert_eq!(a.layers.is_empty(), cap.unwrap_or(u64::MAX) >= 24 * GIB);
        assert!(a.need[0] <= s.effective(0).free());
    }
    let mut s = snapshot(false);
    s.raw[0].budget = 0;
    assert!(c.choose(&m, &s, None, &order).is_err());
    s.raw[0].size = 0;
    assert!(c.choose(&m, &s, None, &order).is_err());
}
#[test]
fn host_ram_and_heap_are_independent() {
    let Some(m) = model() else { return };
    let order = SpillOrder::default();
    let c = Runtime {
        cache_limit: Some(0),
        ..profile()
    }
    .cost()
    .unwrap();
    let mut s = snapshot(false);
    let a = c.choose(&m, &s, Some(22), &order).unwrap();
    assert_eq!(
        a.need[2],
        a.plan.bytes(Heap::Host) + GIB + 2 * weights::STAGING
    );
    assert_eq!(a.need[2], 10 * GIB + GIB / 16);
    s.raw[2].budget = 7498 * GIB / 1000;
    assert!(
        c.choose(&m, &s, Some(22), &order)
            .unwrap_err()
            .contains("host:")
    );
    s.raw[2].budget = a.need[2];
    s.ram = a.system;
    a.check(&s).unwrap();
    s.ram -= 1;
    assert!(a.check(&s).unwrap_err().contains("system RAM"));
    for alias in [0, 1] {
        s.indices[2] = alias;
        assert!(
            c.choose(&m, &s, None, &order)
                .unwrap_err()
                .contains("separate")
        );
    }
}
#[test]
fn decoder_geometry() {
    for ctx in [65536, 98304, 131072, 262144] {
        for q8 in [true, false] {
            for seqs in [1, 2] {
                for chunk in [1024, 2048] {
                    for vision in [None, Some((1234567, 850 << 20, 60 << 20))] {
                        let (cells, hot) = engine::decode::seq_room(ctx, q8, seqs);
                        for h in [hot, 4096, cells.min(65536)] {
                            let r = Runtime {
                                ctx: cells,
                                hot: h,
                                q8,
                                seqs,
                                chunk,
                                vision,
                                shortlist: 49152,
                                row: 1680,
                                ..profile()
                            };
                            let c = r.cost().unwrap();
                            assert!(c.decoder > c.kv + c.slot_bytes);
                            assert_eq!(c.host_kv > 0, h < cells);
                            assert_eq!(
                                c.prefill,
                                engine::decode::Decoder::prefill_plan(cells, chunk).bytes()
                            );
                            assert_eq!(
                                c.decoder + c.host_kv + engine::decode::STEP_BYTES,
                                engine::decode::text_buffers(cells, h, q8, seqs).unwrap()
                                    + 49152 * 1680
                            );
                            assert_eq!(c.vision_host > 0, vision.is_some());
                        }
                    }
                }
            }
        }
    }
    for r in [
        Runtime {
            hot: 3,
            ..profile()
        },
        Runtime {
            seqs: 3,
            ..profile()
        },
        Runtime {
            chunk: 1025,
            ..profile()
        },
        Runtime {
            hot: 4096,
            cache_limit: Some(1),
            ..profile()
        },
    ] {
        assert!(r.cost().is_err());
    }
}
#[test]
fn resnapshot_before_upload_and_on_reload() {
    let Some(m) = model() else { return };
    let c = profile().cost().unwrap();
    let order = SpillOrder::default();
    let mut s = snapshot(false);
    let a = c.choose(&m, &s, None, &order).unwrap();
    assert_eq!(a.plan, weights::plan(&m));
    s.raw[0].budget = a.need[0] - 1;
    assert!(a.check(&s).is_err());
    assert_eq!(c.choose(&m, &s, None, &order).unwrap().layers, vec![0]);
    assert!(c.choose(&m, &s, Some(0), &order).is_err());
    s.raw[0].budget += 1;
    a.check(&s).unwrap();
}

#[test]
fn serving_tensor_set_matches_the_selected_depth() {
    let Some(m) = model() else { return };
    let order = SpillOrder::default();
    let cost = profile().cost().unwrap();
    for shared in [true, false] {
        let s = snapshot(shared);
        for n in 0..=40 {
            for mtp in [true, false] {
                let a = cost.choose_serving(&m, &s, Some(n), &order, mtp).unwrap();
                assert_eq!(a.plan, weights::serving_plan(&m, true, n, mtp));
                assert_eq!(a.plan.placements.len(), if mtp { 911 } else { 881 });
                let draft: Vec<_> = a
                    .plan
                    .placements
                    .iter()
                    .filter(|p| m.tensors()[p.tensor].name.starts_with("blk.40."))
                    .collect();
                assert_eq!(draft.len(), if mtp { 30 } else { 0 });
                assert!(draft.iter().all(|p| p.heap == Heap::Device));
            }
        }
        let mut capped = s;
        capped.cap = Some(20 * GIB);
        let full = cost
            .choose_serving(&m, &capped, None, &order, true)
            .unwrap();
        let text = cost
            .choose_serving(&m, &capped, None, &order, false)
            .unwrap();
        assert!(text.layers.is_empty());
        assert!(!full.layers.is_empty());
    }
}

#[test]
fn optional_cache_shrinks_before_mandatory_load_is_refused() {
    let Some(m) = model() else { return };
    let c = profile().cost().unwrap();
    let order = SpillOrder::default();
    let mut s = snapshot(false);
    let all = c.choose(&m, &s, Some(18), &order).unwrap();
    let weights = all.plan.bytes(Heap::Host);
    let keep = engine::decode::HOST_KEEP;
    let slot = engine::decode::checkpoint_capacity(1) / engine::decode::CKPT_SLOTS as u64;
    assert_eq!(all.need[2], weights + keep + c.checkpoints + c.park_target);
    s.raw[2].budget = weights + keep + c.checkpoints + GIB;
    let reduced = all.recheck(&s).unwrap();
    assert_eq!(reduced.cost.checkpoints, c.checkpoints);
    assert_eq!(reduced.cost.park_target, GIB);
    s.raw[2].budget = weights + keep + 2 * slot - 1;
    let one = reduced.recheck(&s).unwrap();
    assert_eq!((one.cost.checkpoints, one.cost.park_target), (slot, 0));
    s.raw[2].budget = 10 * GIB;
    s.raw[0].budget = one.need[0];
    let none = c.choose(&m, &s, None, &order).unwrap();
    assert_eq!(none.layers.len(), 18);
    assert_eq!((none.cost.checkpoints, none.cost.park_target), (0, 0));
    s.raw[2].budget = none.need[2] - 1;
    assert!(
        c.choose(&m, &s, None, &order)
            .unwrap_err()
            .contains("host:")
    );
    s.raw[2] = heap(32);
    s.ram = none.system;
    let low = c.choose(&m, &s, None, &order).unwrap();
    // Two slots fit into the RAM released by upload staging.
    assert_eq!((low.cost.checkpoints, low.cost.park_target), (2 * slot, 0));
    assert_eq!(low.system, none.system);
    s.ram -= 1;
    assert!(
        c.choose(&m, &s, None, &order)
            .unwrap_err()
            .contains("system RAM")
    );
}

#[test]
fn auto_count_stays_fixed_and_uncapped_xtx_does_not_spill() {
    use engine::budget::auto_count;
    let xtx = "AMD Radeon RX 7900 XTX (RADV NAVI31)";
    assert_eq!(auto_count(xtx, None, None), Some(0));
    assert_eq!(auto_count(xtx, Some(16 * GIB), None), None);
    for other in ["RX 7900 XT", "RX 7900 XTXM", "RX 7800 XT"] {
        assert_eq!(auto_count(other, None, None), None);
        assert_eq!(auto_count(other, None, Some(12)), Some(12));
    }
}

#[test]
fn ordinary_device_reserve_matches_planned_two_seat_load() {
    let Some(m) = model() else { return };
    for (ctx, hot) in [(65536, 65536), (262144, 41984), (262144, 65536)] {
        let runtime = Runtime {
            ctx,
            hot,
            seqs: 2,
            ..profile()
        };
        let mut cost = runtime.cost().unwrap();
        assert_eq!(
            cost.kv,
            22 * engine::attn::AttnCache::bytes_hot(ctx, true, hot)
        );
        assert_eq!(
            cost.slot_bytes,
            22 * engine::attn::AttnCache::slot_bytes(
                ctx,
                true,
                engine::attn::seq_slots(ctx, hot, 2)
            )
        );
        let one = Runtime { seqs: 1, ..runtime }.cost().unwrap();
        assert!(cost.decoder > one.decoder);
        for shared in [true, false] {
            let mut s = snapshot(shared);
            let plan = cost
                .choose(&m, &s, Some(12), &SpillOrder::default())
                .unwrap();
            let weights = plan.plan.bytes(Heap::Device)
                + if shared {
                    plan.plan.bytes(Heap::Bar)
                } else {
                    0
                };
            assert_eq!(plan.need[0], weights + cost.device_reserve(shared).unwrap());
            s.raw[0].budget = plan.need[0] - 1;
            if shared {
                s.raw[1] = s.raw[0];
            }
            assert!(plan.check(&s).unwrap_err().contains("short 1 bytes"));
        }
        let base = cost.device_reserve(true).unwrap();
        cost.keep = gpu::DeviceKeep::from_mib(64).unwrap();
        assert_eq!(base - cost.device_reserve(true).unwrap(), 192 << 20);
        cost.reserve = u64::MAX;
        assert!(cost.device_reserve(false).is_err());
    }
}
