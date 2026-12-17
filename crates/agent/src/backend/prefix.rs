//! Admission for the verified Qwen4 tokenizer. A reusable prefix must end
//! at a complete native segment or a verified legacy control token.
use super::*;
use std::sync::Arc;

const START: &str = "<|im_start|>";
const TOKEN: u32 = 248045;
const MIN_BYTES: usize = 4096;
const MAX_BYTES: usize = 4 << 20;
const MAX_IDS: usize = 1 << 20;
const MAX_SEGMENTS: usize = 262144;
// Only this audited vocabulary has the guaranteed, non-overlapping
// special-token boundary used by server::api::prompt_tokens.
use super::registry::PRIMARY;

// A probe can share the original buffers without replacing the live entry.
#[derive(Clone, Default)]
pub struct Prefix {
    fingerprint: String,
    text: Arc<str>,
    /// Exclusive UTF-8 byte ends and special-token permissions. None is the
    /// legacy whole-string protocol and can never match a segmented prompt.
    segments: Option<Arc<[(usize, bool)]>>,
    ids: Arc<[u32]>,
}

impl Prefix {
    pub fn enabled(&mut self, config: &Value) -> Option<&mut Self> {
        let fingerprint = config["fingerprint"].as_str()?;
        if self.fingerprint != fingerprint {
            *self = Self {
                fingerprint: fingerprint.to_owned(),
                ..Self::default()
            };
        }
        (config["adapter"] == Format::Engine.id() && config["ngram"]["primary_sha256"] == PRIMARY)
            .then_some(self)
    }

    // No per-segment token counts cross the wire. On an edit, walk the
    // audited control tokens in lockstep with the old protocol headers.
    // Only reuse whole segments with identical bytes, cuts AND permissions.
    // Never interpret marker text inside a data segment as a boundary.
    fn shared_segments(&self, prompt: &str, cuts: &[(usize, bool)]) -> (usize, usize, usize) {
        let Some(old) = &self.segments else {
            return (0, 0, 0);
        };
        if cuts.starts_with(old) && prompt.starts_with(self.text.as_ref()) {
            return (old.len(), self.text.len(), self.ids.len());
        }
        let mut tokens = self.ids.iter().enumerate().filter(|&(_, &id)| id == TOKEN);
        let mut shared = true;
        let mut start = 0;
        let mut boundary = (0, 0, 0);
        for (i, &(end, special)) in old.iter().enumerate() {
            let segment = &self.text[start..end];
            if special && segment.starts_with(START) {
                let Some((at, _)) = tokens.next() else {
                    return (0, 0, 0);
                };
                if shared {
                    boundary = (i, start, at);
                }
            }
            shared =
                shared && cuts.get(i) == Some(&old[i]) && prompt.get(start..end) == Some(segment);
            start = end;
        }
        if tokens.next().is_some() {
            (0, 0, 0)
        } else {
            boundary
        }
    }

    pub(super) async fn segmented(
        &mut self,
        b: &Backend,
        prompt: &str,
        cuts: Vec<(usize, bool)>,
    ) -> Result<Vec<u32>> {
        let mut start = 0;
        for &(end, _) in &cuts {
            ensure!(
                end > start && prompt.is_char_boundary(end),
                Failure::InvalidTemplate
            );
            start = end;
        }
        ensure!(start == prompt.len(), Failure::InvalidTemplate);
        let (segments, bytes, n) = self.shared_segments(prompt, &cuts);
        let mut ids = self.ids[..n].to_vec();
        if bytes == prompt.len() {
            return Ok(ids);
        }
        let ends: Vec<_> = cuts[segments..]
            .iter()
            .map(|&(end, special)| (end - bytes, special))
            .collect();
        ids.extend(
            b.transport
                .tokenize(&json!({"content":&prompt[bytes..],"segments":ends}))
                .await?,
        );
        if (MIN_BYTES..=MAX_BYTES).contains(&prompt.len())
            && cuts.len() <= MAX_SEGMENTS
            && ids.len() <= MAX_IDS
        {
            self.text = Arc::from(prompt);
            self.segments = Some(cuts.into());
            self.ids = Arc::from(ids.as_slice());
        }
        Ok(ids)
    }

    fn shared_flat(&self, prompt: &str) -> (usize, usize) {
        if self.segments.is_some() || self.ids.is_empty() {
            return (0, 0);
        }
        if prompt.starts_with(self.text.as_ref()) {
            return (self.text.len(), self.ids.len());
        }
        // The cached entry was admitted only after checking marker counts.
        let shared = self
            .text
            .bytes()
            .zip(prompt.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        let mut boundary = (0, 0);
        for ((pos, _), (at, _)) in self
            .text
            .match_indices(START)
            .zip(self.ids.iter().enumerate().filter(|&(_, &id)| id == TOKEN))
        {
            let end = pos + START.len();
            if end > shared {
                break;
            }
            if end >= MIN_BYTES {
                boundary = (end, at + 1);
            }
        }
        boundary
    }

    pub(super) async fn tokenize(&mut self, b: &Backend, prompt: &str) -> Result<Vec<u32>> {
        // Keep the final im_start itself, even when it appeared at the
        // start of an empty generation header. Re-rendered history may
        // rewrite any earlier byte (tools, reasoning, pins or compaction).
        let Some(end) = prompt
            .rfind(START)
            .map(|p| p + START.len())
            .filter(|&n| n >= MIN_BYTES && prompt.len() <= MAX_BYTES)
        else {
            return b.transport.encode(prompt).await;
        };
        let (bytes, n) = self.shared_flat(prompt);
        let mut ids = self.ids[..n].to_vec();
        ids.extend(b.transport.encode(&prompt[bytes..]).await?);
        if let Some(at) = ids.iter().rposition(|&id| id == TOKEN)
            && ids.len() <= MAX_IDS
            && prompt.matches(START).count() == ids.iter().filter(|&&id| id == TOKEN).count()
        {
            self.text = Arc::from(&prompt[..end]);
            self.segments = None;
            self.ids = Arc::from(&ids[..=at]);
        }
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn native_edit_uses_only_verified_protocol_headers() {
        let text = format!("{START}user\n{START}{START}tool\noriginal");
        let user = START.len() + 5;
        let tool = user + START.len();
        let body = tool + START.len() + 5;
        let mut cuts = vec![
            (user, true),
            (tool, false),
            (body, true),
            (text.len(), false),
        ];
        let mut cache = Prefix {
            text: Arc::from(text.as_str()),
            segments: Some(cuts.clone().into()),
            ids: Arc::from([TOKEN, 1, 2, 3, TOKEN, 4, 5]),
            ..Default::default()
        };
        let edited = text.replace("original", "short");
        cuts.last_mut().unwrap().0 = edited.len();
        assert_eq!(cache.shared_segments(&edited, &cuts), (2, tool, 4));
        cuts[1].1 = true;
        assert_eq!(cache.shared_segments(&edited, &cuts), (0, 0, 0));
        cuts[1].1 = false;
        cache.ids = Arc::from([TOKEN, 1, 2, TOKEN, 3, TOKEN, 4]);
        assert_eq!(cache.shared_segments(&edited, &cuts), (0, 0, 0));
    }

    #[tokio::test]
    async fn segmented_reuse_checks_permissions_cuts_and_utf8_offsets() -> Result<()> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let requests = log.clone();
        let b = Backend::native(
            axum::Router::new().fallback(move |bytes: axum::body::Bytes| {
                let req: Value = serde_json::from_slice(&bytes).unwrap();
                let mut requests = requests.lock().unwrap();
                requests.push(req);
                let call = requests.len();
                async move { json!({"tokens":[call]}).to_string() }
            }),
        );
        let mut cache = Prefix::default();
        let text = format!("{}hello{START}", "☃".repeat(1500));
        let n = text.len();
        let mut cuts = vec![(4500, false), (4505, false), (n, false)];
        assert_eq!(cache.segmented(&b, &text, cuts.clone()).await?, [1]);
        cuts.insert(1, (4503, false));
        assert_eq!(cache.segmented(&b, &text, cuts.clone()).await?, [2]);
        *cuts.last_mut().unwrap() = (n, true);
        assert_eq!(cache.segmented(&b, &text, cuts.clone()).await?, [3]);
        assert_eq!(cache.segmented(&b, &text, cuts.clone()).await?, [3]);
        cuts.extend([(n + 2, false), (n + 3, true)]);
        let longer = format!("{text}Ö!");
        assert_eq!(cache.segmented(&b, &longer, cuts.clone()).await?, [3, 4]);
        cuts.push((n - 1, false));
        assert!(cache.segmented(&b, &longer, cuts).await.is_err());
        let log = log.lock().unwrap();
        assert_eq!(log.len(), 4);
        assert!(log[..3].iter().all(|v| v["content"] == text));
        assert_eq!(
            log[3],
            json!({"content":"Ö!","segments":[[2,false],[3,true]]})
        );
        Ok(())
    }

    #[tokio::test]
    async fn only_identical_rendered_text_through_a_special_token_is_reused() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let requests = log.clone();
        let encode = |s: &str| {
            let mut ids = vec![];
            for (i, part) in s.split(START).enumerate() {
                if i != 0 {
                    ids.push(TOKEN);
                }
                ids.extend(part.bytes().map(u32::from));
            }
            ids
        };
        let b = Backend::native(
            axum::Router::new().fallback(move |body: axum::body::Bytes| {
                let v: Value = serde_json::from_slice(&body).unwrap();
                let text = v["content"].as_str().unwrap();
                requests.lock().unwrap().push(text.to_owned());
                let ids = encode(text);
                async move { json!({"tokens":ids}).to_string() }
            }),
        );
        let mut cache = Prefix::default();
        assert!(cache.enabled(&Value::Null).is_none());
        let a = format!("{START}user\n{}{START}assistant\n", "☃".repeat(2000));
        let b2 = format!("{a}answer{START}user\nagain{START}assistant\n");
        let edited = b2.replace("again", "revised");
        let changed = b2.replace("☃", "★");
        for s in [&a, &b2, &edited, &changed] {
            assert_eq!(cache.tokenize(&b, s).await.unwrap(), encode(s));
        }
        assert_eq!(
            *log.lock().unwrap(),
            [
                a,
                format!("assistant\nanswer{START}user\nagain{START}assistant\n"),
                format!("user\nrevised{START}assistant\n"),
                changed
            ]
        );
    }
}

#[cfg(all(test, feature = "native"))]
mod parity;
