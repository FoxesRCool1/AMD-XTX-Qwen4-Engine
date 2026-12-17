//! From a ranking to the tools a request shows. Core tools are counted separately.
use crate::{Mode, rank::Ranking};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub k: usize,
    /// Schema tokens for everything outside the core.
    pub budget: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self { k: 5, budget: 2048 }
    }
}

#[derive(Debug, Serialize, PartialEq, Eq, Clone)]
pub struct Conflict {
    pub id: String,
    pub tokens: usize,
    pub budget: usize,
}

#[derive(Debug, Default, Serialize, Clone)]
pub struct Selection {
    /// Sorted by ID. A new ranking of the same set renders the same prompt.
    pub ids: Vec<String>,
    pub tokens: usize,
    /// A needed tool that does not fit. Reported, never shortened or dropped silently.
    pub conflict: Option<Conflict>,
    /// Nothing matched, or the first places are too close to call.
    pub unclear: bool,
}

pub fn select(
    ranking: &Ranking,
    core: &BTreeSet<String>,
    keep: &BTreeSet<String>,
    limits: Limits,
    threshold: Option<f32>,
    cost: impl Fn(&str) -> usize,
) -> Selection {
    let mut out = Selection::default();
    let mut ids = BTreeSet::new();
    let mut add = |id: &str, must: bool, out: &mut Selection| {
        if core.contains(id) || ids.contains(id) {
            return false;
        }
        let tokens = cost(id);
        if out.tokens + tokens > limits.budget {
            if must && out.conflict.is_none() {
                out.conflict = Some(Conflict {
                    id: id.into(),
                    tokens,
                    budget: limits.budget - out.tokens,
                });
            }
            return false;
        }
        out.tokens += tokens;
        ids.insert(id.to_owned());
        true
    };
    for id in keep {
        add(id, true, &mut out);
    }
    let mut left = limits.k;
    let mut first = true;
    for r in &ranking.tools {
        if r.exact {
            add(&r.id, true, &mut out);
            first = false;
            continue;
        }
        let found = match ranking.used {
            Mode::Bm25 | Mode::Off => r.bm25.is_some(),
            Mode::Blink => r.cosine.is_some(),
            _ => true,
        };
        let likely = threshold.is_none_or(|t| r.probability.is_some_and(|p| p >= t));
        if left == 0 || !found || !likely {
            break;
        }
        if core.contains(&r.id) {
            first = false;
            continue;
        }
        if add(&r.id, first, &mut out) {
            left -= 1;
        }
        first = false;
    }
    let mut scores = ranking.tools.iter().filter(|r| !r.exact).map(|r| r.fused);
    out.unclear = !ranking.tools.iter().any(|r| r.exact)
        && match (scores.next(), scores.next()) {
            (None, _) => true,
            (Some(a), Some(b)) => a - b < 1e-12,
            _ => false,
        };
    out.ids = ids.into_iter().collect();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Access, Entry, Ranker, Registry};
    use serde_json::json;
    use std::time::Duration;

    fn registry() -> Registry {
        let tool = |name: &str, desc: &str, intents: &[&str]| {
            serde_json::from_value::<Entry>(json!({"name":name,"description":desc,
                "intents":intents,"effects":["read"],
                "parameters":{"type":"object","properties":{}}}))
            .unwrap()
            .seal("tickets", true)
            .unwrap()
        };
        let mut r = Registry::default();
        r.replace(
            "tickets",
            vec![
                tool(
                    "find_ticket",
                    "Search the issue tracker",
                    &["suche das Ticket"],
                ),
                tool("close_ticket", "Close an issue", &["schließe das Ticket"]),
                tool(
                    "get_weather",
                    "Weather forecast for a city",
                    &["wie wird das Wetter"],
                ),
                tool("secret_dump", "Search tickets and everything", &[]),
            ],
        )
        .unwrap();
        r
    }
    fn access() -> Access {
        Access {
            sources: ["tickets".into()].into(),
            ..Default::default()
        }
    }

    #[test]
    fn m26_same_width_different_revision_rebuilds_every_row() {
        use crate::vector::Vectors;
        let entries = &registry().snapshot().entries;
        let encoder = decision::Encoder::Ngram;
        let (old, _) = Vectors::build(entries, &encoder, "encoder-a", &Vectors::default());
        let (_, same) = Vectors::build(entries, &encoder, "encoder-a", &old);
        let (new, reused) = Vectors::build(entries, &encoder, "encoder-b", &old);
        assert_eq!(same, entries.len());
        assert_eq!(old.bytes(), new.bytes());
        assert_eq!(reused, 0);
    }

    #[test]
    fn m26_encoder_replacement_invalidates_vectors_and_cached_query() {
        let snap = registry().snapshot();
        let mut r = Ranker::default();
        r.wait = Some(Duration::from_secs(30));
        r.encoder(None).unwrap();
        let q = "search ticket";
        assert_eq!(r.rank(&snap, &access(), q, Mode::Blink).used, Mode::Blink);
        assert!(r.vector_bytes() > 0);
        // Same catalog, dimension and text. A rejected new encoder cannot
        // answer from the previous worker's query and document caches.
        r.encoder(Some("/nonexistent".into())).unwrap();
        let fallback = r.rank(&snap, &access(), q, Mode::Blink);
        assert_eq!(fallback.used, Mode::Bm25);
        assert!(fallback.fallback.is_some());
        assert_eq!(r.vector_bytes(), 0);
        r.encoder(None).unwrap();
        assert_eq!(r.rank(&snap, &access(), q, Mode::Blink).used, Mode::Blink);
        assert_eq!(r.embeddings(), 1);
    }

    #[test]
    fn modes_budgets_exact_names_and_fallbacks() {
        let mut reg = registry();
        let snap = reg.snapshot();
        let none = BTreeSet::new();
        let mut r = Ranker::default();
        let pick = |r: &mut Ranker, q: &str, mode, limits| {
            let ranking = r.rank(&snap, &access(), q, mode);
            (
                select(&ranking, &none, &none, limits, None, |_| 100),
                ranking.used,
                ranking.fallback,
            )
        };
        let five = Limits::default();
        let (s, _, _) = pick(
            &mut r,
            "schließe das Ticket 12",
            Mode::Bm25,
            Limits { k: 1, ..five },
        );
        assert_eq!(s.ids, ["tickets/close_ticket"]);
        assert!(!s.unclear);
        let (s, _, _) = pick(&mut r, "Guten Morgen", Mode::Bm25, five);
        assert!(s.ids.is_empty() && s.unclear);
        let (s, _, _) = pick(&mut r, "x", Mode::Bm25, Limits { k: 0, ..five });
        assert!(s.ids.is_empty());
        // The exact name wins even with k = 0, and a schema that does not fit is reported.
        let q = "use tickets__get_weather";
        let (s, _, _) = pick(&mut r, q, Mode::Bm25, Limits { k: 0, ..five });
        assert_eq!(s.ids, ["tickets/get_weather"]);
        let (s, _, _) = pick(&mut r, q, Mode::Bm25, Limits { k: 1, budget: 99 });
        assert!(s.ids.is_empty());
        assert_eq!(s.conflict.unwrap().id, "tickets/get_weather");
        // No encoder, then one that cannot answer in time: both end at BM25 and say why.
        let (s, used, why) = pick(&mut r, "wetter city", Mode::Hybrid, five);
        assert_eq!(
            (used, why.as_deref()),
            (Mode::Bm25, Some("no encoder configured"))
        );
        assert_eq!(s.ids[0], "tickets/get_weather");
        r.encoder(Some("/nonexistent".into())).unwrap();
        let (_, used, why) = pick(&mut r, "wetter", Mode::Blink, five);
        assert!(used == Mode::Bm25 && why.is_some());
        r.encoder(None).unwrap();
        // These answers have to arrive, however busy the machine is.
        r.wait = Some(Duration::from_secs(60));
        let (s, used, why) = pick(
            &mut r,
            "wetter forecast",
            Mode::Hybrid,
            Limits { k: 1, ..five },
        );
        assert_eq!((used, why), (Mode::Hybrid, None));
        assert_eq!(s.ids, ["tickets/get_weather"]);
        assert_eq!(r.embeddings(), 1);
        // The same request again needs no second embedding.
        pick(&mut r, "wetter forecast", Mode::Blink, five);
        assert_eq!(r.embeddings(), 1);
        let (_, used, why) = pick(&mut r, "wetter forecast", Mode::Adaptive, five);
        assert_eq!(
            (used, why.as_deref()),
            (Mode::Hybrid, Some("no trained bundle"))
        );
        let (silent, _requests) = crate::vector::Worker::silent();
        r.worker = Some(silent);
        r.wait = Some(Duration::ZERO);
        for expected in ["encoder timeout", "encoder busy or stopped"] {
            let (_, used, why) = pick(&mut r, "another request", Mode::Hybrid, five);
            assert_eq!((used, why.as_deref()), (Mode::Bm25, Some(expected)));
        }
    }

    #[test]
    fn forbidden_tools_do_not_shift_ranks_and_order_never_shows() {
        let mut reg = registry();
        let snap = reg.snapshot();
        let mut r = Ranker::default();
        let mut a = access();
        let all = r.rank(&snap, &a, "search ticket", Mode::Bm25).tools;
        assert!(all.iter().any(|t| t.id == "tickets/secret_dump"));
        a.sources.clear();
        assert!(
            r.rank(&snap, &a, "search ticket", Mode::Bm25)
                .tools
                .is_empty()
        );
        let none = BTreeSet::new();
        let keep = BTreeSet::from(["tickets/get_weather".to_owned()]);
        let mut one = r.rank(&snap, &access(), "search ticket", Mode::Bm25);
        let first = select(&one, &none, &keep, Limits::default(), None, |_| 1);
        one.tools.reverse();
        let second = select(&one, &none, &keep, Limits::default(), None, |_| 1);
        assert_eq!(first.ids, second.ids);
        let mut sorted = first.ids.clone();
        sorted.sort();
        assert_eq!(first.ids, sorted);
        assert!(first.ids.contains(&"tickets/get_weather".to_owned()));
    }
}
