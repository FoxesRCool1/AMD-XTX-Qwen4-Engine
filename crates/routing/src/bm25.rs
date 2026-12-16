//! The plain baseline: BM25 over name, synonyms, description, requests and parameter names.
use crate::{Entry, text::tokens};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

const K1: f64 = 1.2;
const B: f64 = 0.75;
// Term frequency weights. Parameters separate look-alikes but say little on their own.
const NAME: f64 = 3.;
const SYNONYM: f64 = 2.;
const TEXT: f64 = 1.;
const PARAM: f64 = 0.5;

struct Doc {
    id: String,
    terms: HashMap<String, f64>,
    len: f64,
}

pub struct Index {
    docs: Vec<Doc>,
    seen: HashMap<String, usize>,
    mean: f64,
}

impl Index {
    pub fn new(entries: &BTreeMap<String, Arc<Entry>>) -> Self {
        let mut docs = Vec::with_capacity(entries.len());
        let mut seen = HashMap::new();
        for (id, e) in entries {
            let mut terms = HashMap::<String, f64>::new();
            let mut add = |text: &str, weight: f64| {
                for t in tokens(text) {
                    *terms.entry(t).or_default() += weight;
                }
            };
            add(&e.name, NAME);
            add(&e.namespace, TEXT);
            add(&e.description, TEXT);
            for s in &e.synonyms {
                add(s, SYNONYM);
            }
            // Average over the requests, so a tool with more examples has no advantage.
            let share = TEXT * 3. / e.intents.len().max(1) as f64;
            for s in &e.intents {
                add(s, share);
            }
            for p in e.parameter_names() {
                add(p, PARAM);
            }
            for t in terms.keys() {
                *seen.entry(t.clone()).or_insert(0) += 1;
            }
            // Hash order must not reach a sum of floats.
            let mut counts: Vec<f64> = terms.values().copied().collect();
            counts.sort_by(f64::total_cmp);
            docs.push(Doc {
                id: id.clone(),
                len: counts.iter().sum(),
                terms,
            });
        }
        let mean = docs.iter().map(|d| d.len).sum::<f64>() / docs.len().max(1) as f64;
        Self { docs, seen, mean }
    }

    /// Positive scores, best first, ties by ID.
    pub fn search(&self, query: &str, allow: impl Fn(&str) -> bool) -> Vec<(String, f64)> {
        let mut terms = tokens(query);
        terms.sort();
        terms.dedup();
        let n = self.docs.len() as f64;
        let idf: Vec<_> = terms
            .iter()
            .filter_map(|t| {
                let df = *self.seen.get(t)? as f64;
                Some((t, (1. + (n - df + 0.5) / (df + 0.5)).ln()))
            })
            .collect();
        let mut hits: Vec<_> = self
            .docs
            .iter()
            .filter(|d| allow(&d.id))
            .filter_map(|d| {
                let score: f64 = idf
                    .iter()
                    .filter_map(|(t, idf)| {
                        let tf = *d.terms.get(*t)?;
                        let norm = K1 * (1. - B + B * d.len / self.mean);
                        Some(idf * tf * (K1 + 1.) / (tf + norm))
                    })
                    .sum();
                (score > 0.).then(|| (d.id.clone(), score))
            })
            .collect();
        hits.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        hits
    }
    pub fn len(&self) -> usize {
        self.docs.len()
    }
    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }
}
