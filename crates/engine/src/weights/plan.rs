//! Placement of the main shard in device, BAR and optional host arenas.

use super::{BAR, HOST_ONLY, Model};
use gpu::{ALIGN, ARENA_MAX, Heap};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    /// Index into `Model::tensors()`.
    pub tensor: usize,
    pub heap: Heap,
    /// Index into the arena list of that heap's plan.
    pub arena: usize,
    pub offset: u64,
    pub bytes: u64,
}

/// Arena sizes and tensor placements; pure function of the tensor directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub placements: Vec<Placement>,
    /// (heap, size) per arena, sizes rounded up to [`ALIGN`].
    pub arenas: Vec<(Heap, u64)>,
}

impl Plan {
    pub fn bytes(&self, heap: Heap) -> u64 {
        self.arenas
            .iter()
            .filter(|a| a.0 == heap)
            .map(|a| a.1)
            .sum()
    }
}

pub fn plan(model: &Model) -> Plan {
    plan_with(model, true)
}

/// [`plan`]; with `bar` false the [`BAR`] tensors go to the device heap as well (no kernel or host code
/// depends on where a weight lives: the 1 GiB window is shared with the desktop and can be full).
pub fn plan_with(model: &Model, bar: bool) -> Plan {
    build::<false>(model, bar, 0, true)
}

/// Keep the routed matrices of the first `layers` trunk blocks in GPU-addressable host memory.
/// No change to their format or strides. The shared experts and MTP stay on the card.
pub fn plan_experts(model: &Model, bar: bool, layers: usize) -> Plan {
    serving_plan(model, bar, layers, true)
}

/// Use the same tensor set for memory admission and for the server upload.
pub fn serving_plan(model: &Model, bar: bool, layers: usize, mtp: bool) -> Plan {
    if layers == 0 {
        return build::<false>(model, bar, 0, mtp);
    }
    assert!(layers <= crate::decode::N_LAYER);
    build::<true>(model, bar, (1 << layers) - 1, mtp)
}

/// The first N entries of a measured permutation, or the normal prefix.
#[derive(Clone, Debug, Default)]
pub struct SpillOrder(Option<[usize; crate::decode::N_LAYER]>);

impl SpillOrder {
    pub fn parse(value: &str) -> Result<Self, String> {
        let mut order = [0; crate::decode::N_LAYER];
        let mut seen = [false; crate::decode::N_LAYER];
        let mut count = 0;
        for id in value.split(',') {
            let i = id
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|&i| i < seen.len())
                .ok_or("spill order needs layer IDs 0 to 39")?;
            if std::mem::replace(&mut seen[i], true) {
                return Err(format!("duplicate layer {i} in spill order"));
            }
            order[count] = i;
            count += 1;
        }
        if count != seen.len() {
            return Err("supply a complete permutation of all 40 layers".into());
        }
        Ok(Self(Some(order)))
    }

    pub fn layers(&self, n: usize) -> Vec<usize> {
        self.0
            .map_or_else(|| (0..n).collect(), |ids| ids[..n].to_vec())
    }

    pub fn plan(&self, model: &Model, bar: bool, n: usize) -> Plan {
        self.serving_plan(model, bar, n, true)
    }

    pub(crate) fn serving_plan(&self, model: &Model, bar: bool, n: usize, mtp: bool) -> Plan {
        if n == 0 || self.0.is_none() {
            return serving_plan(model, bar, n, mtp);
        }
        let mask = self.layers(n).iter().fold(0, |bits, i| bits | (1u64 << i));
        build::<true>(model, bar, mask, mtp)
    }
}

fn build<const HOST: bool>(model: &Model, bar: bool, layers: u64, mtp: bool) -> Plan {
    let ts = model.tensors();
    let mut order: Vec<usize> = (0..ts.len())
        .filter(|&i| ts[i].shard == 0 && !HOST_ONLY.contains(&ts[i].name.as_str()))
        .filter(|&i| mtp || !ts[i].name.starts_with("blk.40."))
        .collect();
    order.sort_by_key(|&i| ts[i].offset);
    let mut arenas: Vec<(Heap, u64)> = Vec::new();
    let mut placements = Vec::new();
    let heaps: &[Heap] = if HOST {
        &[Heap::Device, Heap::Bar, Heap::Host]
    } else {
        &[Heap::Device, Heap::Bar]
    };
    for &heap in heaps {
        let mut cur: Option<usize> = None;
        for &i in &order {
            let t = &ts[i];
            let h = if HOST && host_expert(&t.name, layers) {
                Heap::Host
            } else if bar && BAR.contains(&t.name.as_str()) {
                Heap::Bar
            } else {
                Heap::Device
            };
            if h != heap {
                continue;
            }
            let bytes = t.n_bytes();
            assert!(bytes <= ARENA_MAX, "{} does not fit one arena", t.name);
            let a = match cur {
                Some(a) if arenas[a].1.next_multiple_of(ALIGN) + bytes <= ARENA_MAX => a,
                _ => {
                    arenas.push((heap, 0));
                    arenas.len() - 1
                }
            };
            cur = Some(a);
            let offset = arenas[a].1.next_multiple_of(ALIGN);
            arenas[a].1 = offset + bytes;
            placements.push(Placement {
                tensor: i,
                heap,
                arena: a,
                offset,
                bytes,
            });
        }
    }
    for a in &mut arenas {
        a.1 = a.1.next_multiple_of(ALIGN);
    }
    Plan { placements, arenas }
}

fn host_expert(name: &str, layers: u64) -> bool {
    let Some((block, tensor)) = name.strip_prefix("blk.").and_then(|s| s.split_once('.')) else {
        return false;
    };
    matches!(
        tensor,
        "ffn_gate_exps.weight" | "ffn_up_exps.weight" | "ffn_down_exps.weight"
    ) && block
        .parse::<usize>()
        .is_ok_and(|i| i < crate::decode::N_LAYER && layers & (1 << i) != 0)
}

#[test]
fn routed_only() {
    assert!(host_expert("blk.9.ffn_up_exps.weight", 1 << 9));
    assert!(!host_expert("blk.10.ffn_up_exps.weight", 1 << 9));
    assert!(!host_expert("blk.40.ffn_down_exps.weight", u64::MAX));
    assert!(!host_expert("blk.0.ffn_gate_shexp.weight", u64::MAX));
    assert!(!host_expert("blk.0.ffn_gate_inp.weight", u64::MAX));
}
