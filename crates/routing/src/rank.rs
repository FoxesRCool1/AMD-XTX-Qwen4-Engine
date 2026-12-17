//! One request in, an ordered list of allowed tools out. Every mode has a working fallback.
use crate::{Access, Entry, Snapshot, bm25::Index, features, head::Head, text, vector};
use anyhow::{Result, bail};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Reciprocal rank fusion. A starting value from the literature, not a tuned one.
const FUSE: f64 = 60.;
/// The trained head looks at the best places of the fused list only, as in training.
pub const HEAD: usize = 40;
const LOAD: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Off,
    Rules,
    Bm25,
    Blink,
    Hybrid,
    Adaptive,
}
impl Mode {
    pub fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "rules" => Self::Rules,
            "off" => Self::Off,
            "bm25" => Self::Bm25,
            "blink" => Self::Blink,
            "hybrid" => Self::Hybrid,
            "adaptive" => Self::Adaptive,
            _ => bail!("unknown tool routing mode {s}"),
        })
    }
    pub fn arm(self) -> &'static str {
        match self {
            Self::Rules => "rules",
            Self::Off => "R0",
            Self::Bm25 => "C",
            Self::Blink => "D",
            Self::Hybrid => "E",
            Self::Adaptive => "F",
        }
    }
    pub fn encoder(self) -> bool {
        !matches!(self, Self::Off | Self::Rules | Self::Bm25)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Ranked {
    pub id: String,
    pub bm25: Option<(usize, f64)>,
    pub cosine: Option<(usize, f64)>,
    pub fused: f64,
    /// Set by the trained head only.
    pub probability: Option<f32>,
    pub exact: bool,
}

pub struct Ranking {
    pub tools: Vec<Ranked>,
    /// The mode that produced the order, after any fallback.
    pub used: Mode,
    pub fallback: Option<String>,
}

#[derive(Default)]
pub struct Ranker {
    snapshot: Option<(String, Index)>,
    vectors: vector::Vectors,
    vectors_for: String,
    blink: bool,
    pub(crate) worker: Option<vector::Worker>,
    head: Option<Head>,
    head_note: Option<String>,
    /// Wait for one embedding. The first use also waits for the weights.
    pub wait: Option<Duration>,
    last: Option<(String, Vec<f32>)>,
}

impl Ranker {
    /// Nothing is loaded before the first request that needs it.
    pub fn encoder(&mut self, assets: Option<PathBuf>) -> Result<()> {
        // Invalidate before opening the replacement, even if its thread fails.
        self.worker = None;
        self.blink = assets.is_some();
        self.vectors = vector::Vectors::default();
        self.vectors_for.clear();
        self.last = None;
        self.worker = Some(vector::Worker::start(assets)?);
        Ok(())
    }
    pub fn bundle(&mut self, dir: &std::path::Path) {
        self.head = None;
        match Head::load(dir) {
            Ok((h, note)) => (self.head, self.head_note) = (Some(h), note),
            Err(e) => self.head_note = Some(format!("{e:#}")),
        }
    }
    pub fn head(&self) -> Option<&Head> {
        self.head.as_ref()
    }
    pub fn embeddings(&self) -> u64 {
        self.worker.as_ref().map_or(0, |w| w.queries)
    }
    pub fn vector_bytes(&self) -> usize {
        self.vectors.bytes()
    }

    fn cosine(
        &mut self,
        snap: &Snapshot,
        query: &str,
        allow: impl Fn(&str) -> bool,
    ) -> Result<Vec<(String, f64)>, String> {
        let wait = self.wait.unwrap_or(Duration::from_millis(250));
        let w = self.worker.as_mut().ok_or("no encoder configured")?;
        if self.vectors_for != snap.hash {
            (self.vectors, _) = w.build(&snap.entries, &self.vectors, LOAD.max(wait))?;
            self.vectors_for = snap.hash.clone();
        }
        let same = self.last.as_ref().is_some_and(|(text, _)| text == query);
        if !same {
            self.last = Some((query.into(), w.query(query, wait)?));
        }
        Ok(self.vectors.search(&self.last.as_ref().unwrap().1, allow))
    }

    pub fn rank(&mut self, snap: &Snapshot, access: &Access, query: &str, mode: Mode) -> Ranking {
        if mode == Mode::Rules {
            return rules(snap, access, query);
        }
        if self.snapshot.as_ref().is_none_or(|(h, _)| *h != snap.hash) {
            self.snapshot = Some((snap.hash.clone(), Index::new(&snap.entries)));
        }
        // Filter first. A forbidden tool must not even shift another tool's rank.
        let allow = |id: &str| snap.get(id).is_some_and(|e| !e.manual && access.allowed(e));
        let lexical = self.snapshot.as_ref().unwrap().1.search(query, allow);
        let mut used = mode;
        let mut fallback = None;
        let mut semantic = vec![];
        if mode.encoder() {
            match self.cosine(snap, query, allow) {
                Ok(list) => semantic = list,
                Err(e) => (used, fallback) = (Mode::Bm25, Some(e)),
            }
        }
        let mut map = BTreeMap::<String, Ranked>::new();
        let blank = |id: &String| Ranked {
            id: id.clone(),
            bm25: None,
            cosine: None,
            fused: 0.,
            probability: None,
            exact: false,
        };
        for (i, (id, score)) in lexical.iter().enumerate() {
            let r = map.entry(id.clone()).or_insert_with(|| blank(id));
            r.bm25 = Some((i + 1, *score));
            r.fused += 1. / (FUSE + (i + 1) as f64);
        }
        for (i, (id, score)) in semantic.iter().enumerate() {
            let r = map.entry(id.clone()).or_insert_with(|| blank(id));
            r.cosine = Some((i + 1, *score));
            r.fused += 1. / (FUSE + (i + 1) as f64);
        }
        for (id, e) in &snap.entries {
            if text::mentions(query, &e.alias())
                && access.allowed(e)
                && (!e.native() || e.name.contains('_'))
            {
                map.entry(id.clone()).or_insert_with(|| blank(id)).exact = true;
            }
        }
        let mut tools: Vec<_> = map.into_values().collect();
        sort(&mut tools, used);
        if used == Mode::Adaptive {
            match self.probabilities(snap, query, &mut tools) {
                Ok(()) => sort(&mut tools, used),
                Err(e) => {
                    (used, fallback) = (Mode::Hybrid, Some(e));
                    sort(&mut tools, used);
                }
            }
        }
        Ranking {
            tools,
            used,
            fallback,
        }
    }

    fn probabilities(
        &self,
        snap: &Snapshot,
        query: &str,
        tools: &mut [Ranked],
    ) -> Result<(), String> {
        let missing = || self.head_note.clone().unwrap_or("no trained bundle".into());
        let head = self.head.as_ref().ok_or_else(missing)?;
        if !self.blink {
            return Err("bundle requires the pinned Blink encoder".into());
        }
        let q = features::Query::new(query, tools);
        for r in tools.iter_mut().take(HEAD) {
            let e: &Arc<Entry> = snap.get(&r.id).ok_or("stale index")?;
            let p = head.score(&q.row(e, r)).ok_or("invalid score")?;
            r.probability = Some(p);
        }
        Ok(())
    }
}

// Exact choices first, then the score of the mode, then the ID. Never a raw sum of both scores.
fn sort(tools: &mut [Ranked], mode: Mode) {
    let key = |r: &Ranked| match mode {
        Mode::Bm25 | Mode::Off => r.bm25.map_or(f64::MIN, |x| x.1),
        Mode::Blink => r.cosine.map_or(f64::MIN, |x| x.1),
        Mode::Hybrid | Mode::Rules => r.fused,
        // Probabilities lie above every fused score, so unscored tools stay behind.
        Mode::Adaptive => r.probability.map_or(r.fused, |p| 1. + f64::from(p)),
    };
    tools.sort_by(|a, b| {
        b.exact
            .cmp(&a.exact)
            .then_with(|| key(b).total_cmp(&key(a)))
            .then_with(|| a.id.cmp(&b.id))
    });
}

// Deterministic baseline without corpus frequencies, vectors or fitted thresholds.
// Match a complete identifier or synonym. Prefer the longest matching phrase.
fn rules(snap: &Snapshot, access: &Access, query: &str) -> Ranking {
    let words: std::collections::BTreeSet<_> = text::tokens(query).into_iter().collect();
    let mut tools = vec![];
    for (id, e) in &snap.entries {
        if !access.allowed(e) {
            continue;
        }
        let exact = text::mentions(query, &e.alias());
        if e.manual && !exact {
            continue;
        }
        let count = std::iter::once(&e.name)
            .chain(&e.synonyms)
            .map(|term| text::tokens(term))
            .filter(|tokens| tokens.iter().all(|word| words.contains(word)))
            .map(|tokens| tokens.len())
            .max()
            .unwrap_or_default();
        if exact || count > 0 {
            tools.push(Ranked {
                id: id.clone(),
                bm25: None,
                cosine: None,
                probability: None,
                exact,
                fused: count as f64,
            });
        }
    }
    sort(&mut tools, Mode::Rules);
    Ranking {
        tools,
        used: Mode::Rules,
        fallback: None,
    }
}
