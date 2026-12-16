//! What is known about a request and one tool before any call. Order is part of the bundle.
use crate::{Entry, Ranked, text::tokens};
use std::collections::BTreeSet;

pub const NAMES: [&str; 12] = [
    "bm25_reciprocal_rank",
    "bm25_relative_score",
    "bm25_gap_to_next",
    "cosine",
    "cosine_reciprocal_rank",
    "cosine_gap_to_best",
    "fused",
    "exact_name",
    "name_overlap",
    "query_overlap",
    "log_schema_tokens",
    "log_query_tokens",
];

fn overlap(part: &BTreeSet<String>, whole: &BTreeSet<String>) -> f32 {
    if part.is_empty() {
        return 0.;
    }
    part.intersection(whole).count() as f32 / part.len() as f32
}

pub struct Query {
    terms: BTreeSet<String>,
    /// BM25 scores by rank and the best cosine of the complete fused list.
    scores: Vec<f64>,
    best: f64,
}
impl Query {
    /// `ranked` must be the complete fused list of this request.
    pub fn new(text: &str, ranked: &[Ranked]) -> Self {
        let mut scores: Vec<f64> = ranked.iter().filter_map(|r| Some(r.bm25?.1)).collect();
        scores.sort_by(|a, b| b.total_cmp(a));
        Self {
            terms: tokens(text).into_iter().collect(),
            scores,
            best: ranked
                .iter()
                .filter_map(|r| Some(r.cosine?.1))
                .fold(f64::MIN, f64::max),
        }
    }
    pub fn row(&self, e: &Entry, r: &Ranked) -> [f32; NAMES.len()] {
        let best = self.best;
        let top = self.scores.first().copied().unwrap_or(0.);
        let (rank, score) = r.bm25.unwrap_or((0, 0.));
        let next = self.scores.get(rank).copied().unwrap_or(0.);
        let reciprocal = |rank: usize| if rank == 0 { 0. } else { 1. / rank as f32 };
        let part = |x: f64| if top > 0. { (x / top) as f32 } else { 0. };
        let mut words: BTreeSet<String> = tokens(&e.name).into_iter().collect();
        let name = overlap(&words, &self.terms);
        words.extend(tokens(&e.description));
        for s in e.synonyms.iter().chain(&e.intents) {
            words.extend(tokens(s));
        }
        [
            reciprocal(rank),
            part(score),
            if rank == 0 { 0. } else { part(score - next) },
            r.cosine.map_or(0., |x| x.1 as f32),
            reciprocal(r.cosine.map_or(0, |x| x.0)),
            r.cosine.map_or(0., |x| (x.1 - best) as f32),
            (r.fused * 30.) as f32,
            f32::from(u8::from(r.exact)),
            name,
            overlap(&self.terms, &words),
            (e.estimate() as f32).ln_1p(),
            (self.terms.len() as f32).ln_1p(),
        ]
    }
}
