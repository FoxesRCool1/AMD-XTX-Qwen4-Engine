//! Admission for the verified Qwen4 tokenizer. The server still renders
//! every request. Never splice ordinary BPE pieces at a byte boundary.
use super::*;

const START: &str = "<|im_start|>";
const TOKEN: u32 = 248045;
// Only this audited vocabulary has the guaranteed, non-overlapping
// special-token boundary used by server::api::prompt_tokens.
use super::registry::PRIMARY;

#[derive(Default)]
pub struct Prefix {
    fingerprint: String,
    text: String,
    ids: Vec<u32>,
}

impl Prefix {
    pub fn enabled(&mut self, config: &Value) -> Option<&mut Self> {
        let fingerprint = config["fingerprint"].as_str()?;
        if self.fingerprint != fingerprint {
            self.text.clear();
            self.ids.clear();
            self.fingerprint = fingerprint.to_owned();
        }
        (config["adapter"] == Format::Engine.id() && config["ngram"]["primary_sha256"] == PRIMARY)
            .then_some(self)
    }

    pub(super) async fn tokenize(&mut self, b: &Backend, prompt: &str) -> Result<Vec<u32>> {
        // Keep the final im_start itself, even when it appeared at the
        // start of an empty generation header. Re-rendered history may
        // rewrite any earlier byte (tools, reasoning, pins or compaction).
        let Some(end) = prompt
            .rfind(START)
            .map(|p| p + START.len())
            .filter(|&n| n >= 4096 && prompt.len() <= 4 << 20)
        else {
            return b.transport.encode(prompt).await;
        };
        let ids = if let Some(tail) = prompt.strip_prefix(&self.text)
            && !self.ids.is_empty()
        {
            let mut ids = self.ids.clone();
            ids.extend(b.transport.encode(tail).await?);
            ids
        } else {
            b.transport.encode(prompt).await?
        };
        if let Some(at) = ids.iter().rposition(|&id| id == TOKEN)
            && ids.len() <= 262144
            && prompt.matches(START).count() == ids.iter().filter(|&&id| id == TOKEN).count()
        {
            self.text = prompt[..end].to_owned();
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
