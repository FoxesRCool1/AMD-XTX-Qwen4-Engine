//! CPU features shared by serving and offline learning. No outcome, task ID or seed input.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Arc;
#[cfg(feature = "blink")]
use std::{
    path::PathBuf,
    sync::{Mutex, Weak},
};

pub const SCHEMA: &str = include_str!("../../../configs/decision/features.json");
pub const MODEL: &str = "728507cfe6788644c6186c18d883c3804468cd14fa317d938a596c12b34df88d";
pub const TOKENIZER: &str = "ef35c27d219591f17dede1e0c14f4c5b9ccf5240faad4b1bb24bcbf51470b97d";
pub const TEMPLATE: &str = "50383841da44f207c2963a785171af043576cd160e905140878537cf72dd4e78";
pub const REV: &str = "6221f95907a4522e78e9e7663ec65bf86edcffa7";
pub const QWEN: &str = "9ac1d6d207656af457571f7acd06896f0af1a71c40cd14ea1c99d2c1d2bd1832";
pub const PLE: &str = "419b93856e79a6f2338160d98d3b6b75042c57786af92c3010405b7b808dc4b4";
pub type Result<T> = std::result::Result<T, String>;

pub fn sha(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 15) as usize] as char);
    }
    out
}

pub fn checked(path: &Path, size: u64, digest: &str) -> Result<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(size + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 != size || sha(&bytes) != digest {
        return Err("size or checksum".into());
    }
    Ok(bytes)
}

#[derive(Default, Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Input {
    pub text: String,
    pub previous: Option<String>,
    /// Indices 8..32 in features.json. Absent is unknown, never success.
    pub state: [Option<f32>; 24],
}

#[derive(Serialize, Clone)]
pub struct Features {
    pub values: Vec<Option<f32>>,
    pub truncated: [bool; 2],
    pub tokens: [usize; 2],
}

fn normalize(mut v: Vec<f32>) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for x in &mut v {
            *x /= norm;
        }
    }
    v
}

fn ngram(text: &str) -> Vec<f32> {
    let chars: Vec<_> = text.to_lowercase().chars().collect();
    let mut v = vec![0.; 256];
    for n in 3..=5 {
        for window in chars.windows(n) {
            let mut h = 2166136261u32;
            for c in window {
                for b in c.encode_utf8(&mut [0; 4]).bytes() {
                    h = (h ^ b as u32).wrapping_mul(16777619);
                }
            }
            v[(h % 256) as usize] += 1.;
        }
    }
    normalize(v)
}

pub enum Encoder {
    Ngram,
    #[cfg(feature = "blink")]
    Blink {
        tokenizer: model2vec_rs::model::StaticTokenizer,
        table: Vec<u8>,
    },
}
impl Encoder {
    #[cfg(feature = "blink")]
    pub fn blink(base: &Path) -> Result<Self> {
        checked(
            &base.join("config.json"),
            86,
            "829feadfefd9a20c0b23995cbc0d946b49c9b52f055580576d9f305facc55280",
        )?;
        let bytes = checked(&base.join("tokenizer.json"), 11647800, TOKENIZER)?;
        let tokenizer =
            model2vec_rs::model::StaticTokenizer::from_bytes(bytes).map_err(|e| e.to_string())?;
        let table = checked(&base.join("model.safetensors"), 64000088, MODEL)?;
        // The entire pinned file, including the 88-byte I8 [250000,256] header, was hashed.
        Ok(Self::Blink { tokenizer, table })
    }
    #[cfg(not(feature = "blink"))]
    pub fn blink(_: &Path) -> Result<Self> {
        Err("blink feature required".into())
    }

    fn field(&self, text: &str) -> (Vec<f32>, usize, bool) {
        match self {
            Self::Ngram => (ngram(text), 0, false),
            #[cfg(feature = "blink")]
            Self::Blink { tokenizer, table } => {
                let mut ids = tokenizer.tokenize(text, None);
                let n = ids.len();
                if n > 256 {
                    ids.drain(128..n - 128);
                }
                let mut v = vec![0.; 256];
                // model2vec-rs pool_ids is private and prefix-only. Sum the selected INT8 rows directly.
                for id in ids {
                    let start = 88 + id as usize * 256;
                    for (dst, b) in v.iter_mut().zip(&table[start..start + 256]) {
                        *dst += *b as i8 as f32;
                    }
                }
                (normalize(v), n, n > 256)
            }
        }
    }
    /// The normalized vector of one text, its token count and whether the middle was cut.
    pub fn embed(&self, text: &str) -> (Vec<f32>, usize, bool) {
        self.field(text)
    }
    /// One table per process and directory, however many consumers it has.
    #[cfg(feature = "blink")]
    pub fn shared(base: &Path) -> Result<Arc<Self>> {
        static OPEN: Mutex<Vec<(PathBuf, Weak<Encoder>)>> = Mutex::new(Vec::new());
        let mut open = OPEN.lock().map_err(|_| "encoder lock")?;
        if let Some(e) = open
            .iter()
            .find_map(|(p, e)| (p == base).then(|| e.upgrade())?)
        {
            return Ok(e);
        }
        let e = Arc::new(Self::blink(base)?);
        open.retain(|(_, e)| e.strong_count() > 0);
        open.push((base.into(), Arc::downgrade(&e)));
        Ok(e)
    }
    #[cfg(not(feature = "blink"))]
    pub fn shared(_: &Path) -> Result<Arc<Self>> {
        Err("blink feature required".into())
    }
    pub fn encode(&self, input: &Input) -> Result<Features> {
        let prev = input.previous.as_deref().unwrap_or("");
        if input.text.len() > 262144
            || prev.len() > 262144
            || input
                .state
                .iter()
                .flatten()
                .any(|x| !x.is_finite() || *x < 0.)
        {
            return Err("invalid or oversized input".into());
        }
        let (a, n, t) = self.field(&input.text);
        let (b, m, u) = self.field(prev);
        let s = input.text.to_lowercase();
        let any = |words: &[&str]| words.iter().any(|w| s.contains(w));
        let flags = [
            input.previous.is_some(),
            s.contains('?'),
            s.contains("```"),
            any(&["/", "\\", ".rs", ".py"]),
            any(&["nicht", "kein", "never", "not ", "don't"]),
            any(&["nochmal", "noch mal", "erneut", "again", "rerun"]),
        ];
        let mut values: Vec<_> = a.into_iter().chain(b).map(Some).collect();
        values.push(Some(input.text.chars().count() as f32));
        values.push(Some(prev.chars().count() as f32));
        values.extend(flags.map(|b| Some(u8::from(b) as f32)));
        values.extend(input.state);
        Ok(Features {
            values,
            truncated: [t, u],
            tokens: [n, m],
        })
    }
}
/// An unset limit means the extra-cap experiment is unavailable.
pub fn cap(
    requested: usize,
    total: Option<usize>,
    reserve: usize,
    server: Option<usize>,
) -> Option<usize> {
    Some(requested.min(total?.saturating_sub(reserve)).min(server?))
}

mod bundle;
pub use bundle::{Bundle, Decision};
mod worker;
pub use worker::Worker;

#[test]
fn caps() {
    assert_eq!(cap(5, Some(3), 4, Some(8)), Some(0));
    assert_eq!(cap(0, Some(3), 2, Some(8)), Some(0));
    assert_eq!(cap(10, Some(usize::MAX), 0, Some(2)), Some(2));
    assert_eq!(cap(5, None, 0, Some(3)), None);
    assert_eq!(cap(1, Some(2), 0, None), None);
}

#[test]
fn sha_has_canonical_width_and_case() {
    assert_eq!(
        sha(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
