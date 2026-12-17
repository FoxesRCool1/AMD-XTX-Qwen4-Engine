//! `tool_search`: the way out when the first choice missed. Bounded, and never a loop.
use super::*;

impl Router {
    pub(super) fn find(&mut self, scope: &str, a: &Value) -> Result<(Value, Value)> {
        let query = a["query"].as_str().context("missing query")?;
        let limit = a["limit"].as_u64().unwrap_or(5) as usize;
        let start = Instant::now();
        let snap = self.registry.snapshot();
        let mut words = ::routing::text::tokens(query);
        words.sort();
        words.dedup();
        let key = hash(json!([words, limit, snap.hash, self.policy_rev]).to_string());
        let next = if self.handed {
            format!(
                "Call one of these handles with invoke_tool, use the visible tools or say which capability is missing: {}",
                self.offers(scope)
            )
        } else {
            "Use the visible tools or say which capability is missing".into()
        };
        ensure!(
            !self.searched.contains(&key),
            "same search, same catalog. {next}"
        );
        ensure!(
            self.expansions < EXPANSIONS,
            "search limit for this step. {next}"
        );
        self.searched.insert(key);
        self.expansions += 1;
        let mode = match self.show {
            Show::Ranked(mode) => mode,
            _ => Mode::Bm25,
        };
        let embedded = self.ranker.embeddings();
        let ranking = self.ranker.rank(&snap, &self.access, query, mode);
        let mut found = vec![];
        let mut present = vec![];
        let mut tokens = 0;
        for r in &ranking.tools {
            let Some(e) = snap.get(&r.id).cloned() else {
                continue;
            };
            if found.len() == limit || (r.bm25.is_none() && found.len() >= 3) {
                break;
            }
            if matches!(e.name.as_str(), native::SEARCH | native::INVOKE) && e.native() {
                continue;
            }
            if self.visible.contains_key(&e.alias()) {
                present.push(e.alias());
                continue;
            }
            if self.denied(&e).is_err() {
                continue;
            }
            let cost = e.estimate();
            if tokens + cost > self.limits.budget {
                found.push(json!({"name":e.alias(),"unavailable":
                    format!("schema needs {cost} tokens, {} left", self.limits.budget - tokens)}));
                continue;
            }
            tokens += cost;
            if self.handed {
                let handle = self.handles.issue(&e, self.policy_rev, scope, self.turn);
                found.push(json!({"handle":handle,"name":e.alias(),
                    "description":e.description,"parameters":e.function()["function"]["parameters"]}));
            } else {
                self.chosen.insert(e.id(), e.hash.clone());
                self.found.insert(e.id());
                found.push(json!({"name":e.alias(),"description":e.description}));
            }
        }
        // A matching tool the session may not use is worth a sentence, not a workaround.
        let mut blocked = vec![];
        if found.is_empty() {
            let mut open = self.access.clone();
            for e in snap.entries.values() {
                open.capabilities.extend(e.requires.iter().cloned());
            }
            for r in self
                .ranker
                .rank(&snap, &open, query, Mode::Bm25)
                .tools
                .iter()
                .take(3)
            {
                if let Some(e) = snap.get(&r.id)
                    && let Err(why) = self.denied(e)
                {
                    blocked.push(json!({"name":e.alias(),"reason":why.to_string()}));
                }
            }
        }
        present.truncate(3);
        let note = match (found.is_empty(), self.handed) {
            (true, _) => {
                "No further allowed tool matches. Do not work around a missing permission."
            }
            (_, true) => "Call one with invoke_tool.",
            _ => "These tools can be called from your next message on.",
        };
        let event = json!({"v":1,"turn":self.turn,"query_terms":words.len(),"expansion":self.expansions,
            "found":found.iter().map(|f|&f["name"]).collect::<Vec<_>>(),"used":ranking.used,
            "fallback":ranking.fallback,"schema_tokens":tokens,"cache":self.cache_name(),
            "embeddings":self.ranker.embeddings()-embedded,"router_us":start.elapsed().as_micros() as u64});
        let mut out = json!({"tools":found,"note":note});
        if !present.is_empty() {
            out["already_visible"] = json!(present);
        }
        if !blocked.is_empty() {
            out["not_permitted"] = json!(blocked);
        }
        Ok((out, event))
    }
}
