//! Admission for the verified Qwen4 tokenizer. A reusable prefix must end
//! at a complete native segment or a verified legacy control token.
use super::*;

const START: &str = "<|im_start|>";
const TOKEN: u32 = 248045;
const MAX_BYTES: usize = 4 << 20;
const MAX_IDS: usize = 262144;
// Only this audited vocabulary has the guaranteed, non-overlapping
// special-token boundary used by server::api::prompt_tokens.
use super::registry::PRIMARY;

#[derive(Default)]
pub struct Prefix {
    fingerprint: String,
    text: String,
    /// Exclusive UTF-8 byte ends and special-token permissions. None is the
    /// legacy whole-string protocol and can never match a segmented prompt.
    segments: Option<Vec<(usize, bool)>>,
    ids: Vec<u32>,
}

impl Prefix {
    pub fn enabled(&mut self, config: &Value) -> Option<&mut Self> {
        let fingerprint = config["fingerprint"].as_str()?;
        if self.fingerprint != fingerprint {
            self.text.clear();
            self.segments = None;
            self.ids.clear();
            self.fingerprint = fingerprint.to_owned();
        }
        (config["adapter"] == Format::Engine.id() && config["ngram"]["primary_sha256"] == PRIMARY)
            .then_some(self)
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
        // The entire previous open turn is reusable if every segment survived.
        // Never search for an im_start in data. It could be literal source code.
        let ids = if let Some(previous) = &self.segments
            && let Some(suffix) = cuts.strip_prefix(previous.as_slice())
            && let Some(tail) = prompt.strip_prefix(&self.text)
        {
            if tail.is_empty() {
                return Ok(self.ids.clone());
            }
            let mut ids = self.ids.clone();
            let ends: Vec<_> = suffix
                .iter()
                .map(|&(end, special)| (end - self.text.len(), special))
                .collect();
            ids.extend(
                b.transport
                    .tokenize(&json!({"content":tail,"segments":ends}))
                    .await?,
            );
            ids
        } else {
            b.transport
                .tokenize(&json!({"content":prompt,"segments":cuts}))
                .await?
        };
        if (4096..=MAX_BYTES).contains(&prompt.len())
            && cuts.len() <= MAX_IDS
            && ids.len() <= MAX_IDS
        {
            self.text = prompt.to_owned();
            self.segments = Some(cuts);
            self.ids.clone_from(&ids);
        }
        Ok(ids)
    }

    pub(super) async fn tokenize(&mut self, b: &Backend, prompt: &str) -> Result<Vec<u32>> {
        // Keep the final im_start itself, even when it appeared at the
        // start of an empty generation header. Re-rendered history may
        // rewrite any earlier byte (tools, reasoning, pins or compaction).
        let Some(end) = prompt
            .rfind(START)
            .map(|p| p + START.len())
            .filter(|&n| n >= 4096 && prompt.len() <= MAX_BYTES)
        else {
            return b.transport.encode(prompt).await;
        };
        let ids = if self.segments.is_none()
            && let Some(tail) = prompt.strip_prefix(&self.text)
            && !self.ids.is_empty()
        {
            let mut ids = self.ids.clone();
            ids.extend(b.transport.encode(tail).await?);
            ids
        } else {
            b.transport.encode(prompt).await?
        };
        if let Some(at) = ids.iter().rposition(|&id| id == TOKEN)
            && ids.len() <= MAX_IDS
            && prompt.matches(START).count() == ids.iter().filter(|&&id| id == TOKEN).count()
        {
            self.text = prompt[..end].to_owned();
            self.segments = None;
            self.ids = ids[..=at].to_vec();
        }
        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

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
        let changed = b2.replace("☃", "★");
        for s in [&a, &b2, &changed] {
            assert_eq!(cache.tokenize(&b, s).await.unwrap(), encode(s));
        }
        assert_eq!(
            *log.lock().unwrap(),
            [
                a,
                format!("assistant\nanswer{START}user\nagain{START}assistant\n"),
                changed
            ]
        );
    }
}

#[cfg(all(test, feature = "native"))]
mod parity;
