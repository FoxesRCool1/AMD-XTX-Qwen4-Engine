use super::prepare::Prompt;
use std::collections::HashMap;
use std::mem::size_of_val;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokenizer::{TokenType, Tokenizer};

const MARKER: &str = "<|im_start|>";
const MIN_BYTES: usize = 4096;
const MAX_BYTES: usize = 4 << 20;
const MAX_SPANS: usize = 4096;

// Data and protocol segments with the same bytes can have different IDs.
type Spans = [HashMap<Box<str>, Box<[u32]>>; 2];

impl Prompt {
    pub(super) fn encode(
        &self,
        tok: &Tokenizer,
        cache: Option<&PromptTokens>,
    ) -> (Vec<u32>, Option<Pending>) {
        let bytes = match self {
            Self::Flat(s, _) => s.len(),
            Self::Native(p) => p.text().len(),
        };
        if let Some(cache) = cache.filter(|_| (MIN_BYTES..=MAX_BYTES).contains(&bytes))
            && let Some(mut pending) = cache.begin()
        {
            let mut ids = Vec::new();
            match self {
                Self::Flat(s, _) => {
                    for (i, span) in s.split(MARKER).enumerate() {
                        if i != 0 {
                            ids.push(cache.marker_id);
                        }
                        if !span.is_empty() {
                            pending.append(cache, tok, span, true, &mut ids);
                        }
                    }
                }
                Self::Native(p) => {
                    for (span, special) in p.segments() {
                        pending.append(cache, tok, span, special, &mut ids);
                    }
                }
            }
            return (ids, Some(pending));
        }
        let ids = match self {
            Self::Flat(s, _) => tok.encode(s, true),
            Self::Native(p) => p
                .segments()
                .flat_map(|(s, special)| tok.encode(s, special))
                .collect(),
        };
        (ids, None)
    }
}

/// Reuse token IDs for exact rendered spans from the last accepted request.
pub(super) struct PromptTokens {
    marker_id: u32,
    previous: Arc<Mutex<Option<Spans>>>,
    /// Spans taken from the cache / tokenized.
    pub(super) hits: AtomicU64,
    pub(super) misses: AtomicU64,
}

/// The spans of a request that was tokenized through the cache and is not accepted yet.
/// [`Pending::commit`] makes them the cache for the next request; dropping it (the request was
/// rejected: too long for the context, a bad parameter) puts the cache back as it was, so a
/// request that never reaches the engine cannot replace the spans of the conversation before it.
pub struct Pending {
    slot: Arc<Mutex<Option<Spans>>>,
    /// Spans taken over from the cache, new ones, and what the request left in the cache.
    reused: Spans,
    fresh: Spans,
    rest: Spans,
    remaining: usize,
    count: usize,
}

impl Pending {
    pub fn commit(mut self) {
        self.rest = std::mem::take(&mut self.fresh);
    }

    fn append(
        &mut self,
        cache: &PromptTokens,
        tok: &Tokenizer,
        span: &str,
        special: bool,
        ids: &mut Vec<u32>,
    ) {
        let k = usize::from(special);
        if let Some(hit) = self.reused[k].get(span).or_else(|| self.fresh[k].get(span)) {
            ids.extend_from_slice(hit);
            return;
        }
        let mut admit = |tokens: &[u32]| {
            ids.extend_from_slice(tokens);
            let bytes = span.len() + size_of_val(tokens);
            if self.count >= MAX_SPANS || bytes > self.remaining {
                return false;
            }
            self.remaining -= bytes;
            self.count += 1;
            true
        };
        match self.rest[k].remove_entry(span) {
            Some((text, tokens)) => {
                cache.hits.fetch_add(1, Ordering::Relaxed);
                if admit(&tokens) {
                    self.reused[k].insert(text, tokens);
                } else {
                    self.rest[k].insert(text, tokens);
                }
            }
            None => {
                let tokens = tok.encode(span, special).into_boxed_slice();
                cache.misses.fetch_add(1, Ordering::Relaxed);
                if admit(&tokens) {
                    self.fresh[k].insert(span.into(), tokens);
                }
            }
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        // after `commit`: the new spans; otherwise the old cache, whole again
        let mut spans = std::mem::take(&mut self.rest);
        for (next, reused) in spans.iter_mut().zip(&mut self.reused) {
            next.extend(reused.drain());
        }
        *self.slot.lock().unwrap() = Some(spans);
    }
}

impl PromptTokens {
    pub(super) fn new(tok: &Tokenizer) -> Option<Self> {
        let marker_id = tok.token_id(MARKER)?;
        let marker = MARKER.as_bytes();
        let is_special = |ty| {
            matches!(
                ty,
                TokenType::Control | TokenType::UserDefined | TokenType::Unknown
            )
        };
        if !is_special(tok.types[marker_id as usize]) {
            return None;
        }
        // Splitting here is exact if the tokenizer always recognizes this marker.
        // Another special token could overlap it, including across either boundary.
        for (index, token) in tok.tokens.iter().enumerate() {
            if !is_special(tok.types[index]) {
                continue;
            }
            let other = token.as_bytes();
            if other.is_empty() {
                return None;
            }
            for shift in 1 - other.len() as isize..marker.len() as isize {
                if shift == 0 && index == marker_id as usize {
                    continue;
                }
                let start = shift.max(0) as usize;
                let skip = (-shift).max(0) as usize;
                let len = (marker.len() - start).min(other.len() - skip);
                if marker[start..start + len] == other[skip..skip + len] {
                    return None;
                }
            }
        }
        Some(Self {
            marker_id,
            previous: Arc::new(Mutex::new(Some(Spans::default()))),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        })
    }

    // A concurrent caller can encode independently while the cache is borrowed.
    fn begin(&self) -> Option<Pending> {
        let previous = self.previous.lock().unwrap().take()?;
        Some(Pending {
            slot: self.previous.clone(),
            reused: Spans::default(),
            fresh: Spans::default(),
            rest: previous,
            remaining: MAX_BYTES,
            count: 0,
        })
    }
}
