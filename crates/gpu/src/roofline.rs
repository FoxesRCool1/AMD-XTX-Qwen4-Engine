//! Optional diagnostics for one existing submission. Grouped spans use one
//! timestamp at each phase change. Detail uses the usual per-operation markers.
//! Both close with a final stamp after the host barrier. No extra dependencies.

use super::*;
use std::sync::{Arc, OnceLock};

#[derive(Debug)]
pub struct Shader {
    /// FNV-1a of the actual SPIR-V bytes (a lookup key, not an integrity hash).
    pub id: u64,
    pub wave: u32,
    pub spec: Vec<u32>,
    pub local: [u32; 3],
}

impl Shader {
    pub(crate) fn capture(spv: &[u8], code: &[u32], wave: u32, spec: &[u32]) -> Option<Arc<Self>> {
        static DETAIL: OnceLock<bool> = OnceLock::new();
        if !*DETAIL.get_or_init(|| {
            std::env::var("PF_RF").is_ok_and(|v| v == "detail")
                && std::env::var("PF_TRACE").is_ok_and(|v| v == "1")
        }) {
            return None;
        }
        let id = spv.iter().fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
        });
        Some(Arc::new(Self {
            id,
            wave,
            spec: spec.to_vec(),
            local: local_size(code, spec).unwrap_or_default(),
        }))
    }
}

/// Read OpExecutionMode LocalSize, or LocalSizeId with literal constants and
/// specialization overrides. Other expressions are reported as unknown.
fn local_size(code: &[u32], spec: &[u32]) -> Option<[u32; 3]> {
    let mut ids = [0; 3];
    let mut values = [None; 3];
    let mut overrides = [None; 3];
    let mut words = code.get(5..)?;
    while !words.is_empty() {
        let n = (words[0] >> 16) as usize;
        if n == 0 {
            return None;
        }
        let op = words[0] & 0xffff;
        let args = words.get(1..n)?;
        match (op, args) {
            (16, [_, 17, x, y, z]) => return Some([*x, *y, *z]),
            (331, [_, 38, x, y, z]) => ids = [*x, *y, *z],
            // OpDecorate SpecId, OpConstant, OpSpecConstant
            (71, [id, 1, key]) => {
                for i in 0..3 {
                    if *id == ids[i] {
                        overrides[i] = spec.get(*key as usize).copied();
                    }
                }
            }
            (43 | 50, [_, id, v]) => {
                for i in 0..3 {
                    if *id == ids[i] {
                        values[i] = Some(*v);
                    }
                }
            }
            (54, _) => break, // first OpFunction
            _ => {}
        }
        words = &words[n..];
    }
    let at = |i: usize| overrides[i].or(values[i]);
    Some([at(0)?, at(1)?, at(2)?])
}

#[derive(Default)]
pub struct Event {
    pub phase: &'static str,
    pub layer: i32,
    pub dispatches: usize,
    pub name: &'static str,
    pub grid: [u32; 3],
    pub shader: Option<Arc<Shader>>,
    pub bytes: u64,
    /// Logical output rows, token columns, reduction length for dense GEMMs.
    pub mnk: [u32; 3],
}

pub struct Trace {
    pub detail: bool,
    pub events: Vec<Event>,
    pub dispatches: usize,
    pub barriers: usize,
    phase: &'static str,
    layer: i32,
    last: usize,
}

impl Trace {
    fn new(detail: bool) -> Self {
        Self {
            detail,
            events: Vec::new(),
            dispatches: 0,
            barriers: 0,
            phase: "rest",
            layer: -1,
            last: 0,
        }
    }

    pub(crate) fn operation(
        &mut self,
        name: &'static str,
        k: Option<&Kernel>,
        grid: [u32; 3],
        bytes: u64,
    ) {
        self.events.push(Event {
            phase: self.phase,
            layer: self.layer,
            dispatches: usize::from(k.is_some()),
            name,
            grid,
            shader: k.and_then(|k| k.shader.clone()),
            bytes,
            mnk: [0; 3],
        });
    }

    fn close(&mut self, dispatches: usize) {
        self.events.push(Event {
            phase: self.phase,
            layer: self.layer,
            dispatches: dispatches - self.last,
            ..Default::default()
        });
        self.last = dispatches;
    }

    pub(crate) fn finish(&mut self, dispatches: usize, barriers: usize) {
        self.dispatches = dispatches;
        self.barriers = barriers;
        if self.detail {
            self.phase = "rest";
            self.layer = -1;
            self.operation("span", None, [0; 3], 0);
        } else {
            self.close(dispatches);
        }
    }
}

impl Gpu {
    /// Start a selected chunk with one stamp, resetting the pool in this command buffer.
    pub fn record_roofline(&self, detail: bool) -> Result<Recorder<'_>> {
        let mut r = self.record_span()?;
        r.rf = Some(Box::new(Trace::new(detail)));
        r.timed = detail;
        Ok(r)
    }
}

impl Recorder<'_> {
    /// Starts a disjoint phase. In detail mode only the current tag changes.
    #[inline]
    pub fn phase(&mut self, label: &'static str) {
        let Some(rf) = self.rf.as_mut() else { return };
        let old = rf.phase;
        if rf.detail || old == label {
            rf.phase = label;
            return;
        }
        rf.close(self.n_dispatch);
        rf.phase = label;
        self.label_stamp(old);
    }

    #[inline]
    pub fn rf_layer(&mut self, index: i32) {
        if let Some(rf) = self.rf.as_mut() {
            rf.layer = index;
        }
    }

    #[inline]
    pub fn rf_detail(&self) -> bool {
        self.rf.as_ref().is_some_and(|rf| rf.detail)
    }

    /// Annotate the last dense product. The dispatch and specialization remain unchanged.
    #[inline]
    pub fn rf_mnk(&mut self, rows: u32, columns: u32, k: u32) {
        if self.timed
            && let Some(evt) = self.rf.as_mut().and_then(|rf| rf.events.last_mut())
        {
            evt.mnk = [rows, columns, k];
        }
    }
}

impl Commands<'_> {
    pub fn take_roofline(&mut self) -> Option<Box<Trace>> {
        self.rf.take()
    }
}

#[test]
fn literal_and_specialized_workgroups() {
    let mut x = vec![0; 5];
    x.extend([6 << 16 | 16, 3, 17, 256, 1, 1]);
    assert_eq!(local_size(&x, &[]), Some([256, 1, 1]));
    x.truncate(5);
    x.extend([
        6 << 16 | 331,
        3,
        38,
        12,
        13,
        13,
        4 << 16 | 71,
        12,
        1,
        0,
        4 << 16 | 50,
        1,
        12,
        64,
        4 << 16 | 43,
        1,
        13,
        1,
    ]);
    assert_eq!(local_size(&x, &[]), Some([64, 1, 1]));
    assert_eq!(local_size(&x, &[128]), Some([128, 1, 1]));
    x.pop();
    assert_eq!(local_size(&x, &[]), None);
}

#[test]
fn disjoint_phases_close_once() {
    let mut t = Trace::new(false);
    t.close(4);
    t.phase = "score";
    t.close(7);
    t.phase = "topk";
    t.finish(8, 3);
    assert_eq!(
        t.events.iter().map(|e| e.dispatches).collect::<Vec<_>>(),
        [4, 3, 1]
    );
    let mut t = Trace::new(true);
    t.operation("copy", None, [0; 3], 4096);
    t.finish(0, 0);
    assert_eq!(t.events.len(), 2);
    assert_eq!(t.events[0].bytes, 4096);
    assert_eq!(t.events[1].name, "span");
}
