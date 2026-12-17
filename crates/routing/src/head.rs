//! A trained relevance score for (request, tool) pairs. No output neuron per tool, so a
//! new server needs no training. A bundle for observation cannot become active by a flag.
use crate::{features::NAMES, sha};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::io::Read;
use std::path::Path;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
struct Layer {
    inputs: usize,
    /// One row per output: the weights of every input, then the bias.
    rows: Vec<Vec<f32>>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Head {
    version: u8,
    pub kind: String,
    features: Vec<String>,
    tokens: String,
    encoder: String,
    tokenizer: String,
    mean: Vec<f32>,
    scale: Vec<f32>,
    layers: Vec<Layer>,
    /// Calibration of the logit: `sigmoid(a * x + b)`.
    calibration: [f32; 2],
    /// Show every tool at or above this probability.
    pub threshold: f32,
    pub max_k: usize,
    pub purpose: String,
    pub data: String,
    pub seeds: Vec<u32>,
    #[serde(skip)]
    pub digest: String,
}

pub const TOKENS: &str = "text-1";

impl Head {
    fn read(dir: &Path) -> Result<Self> {
        let mut bytes = vec![];
        std::fs::File::open(dir.join("bundle.json"))?
            .take((1 << 20) + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= 1 << 20, "oversized bundle");
        let digest = std::fs::read_to_string(dir.join("bundle.sha256"))?;
        ensure!(digest.trim() == sha(&bytes), "bundle checksum");
        let mut h: Self = serde_json::from_slice(&bytes)?;
        h.digest = digest.trim().into();
        let n = NAMES.len();
        ensure!(
            h.version == 1
                && h.features == NAMES
                && h.tokens == TOKENS
                && h.encoder == decision::MODEL
                && h.tokenizer == decision::TOKENIZER,
            "bundle was made for other features, tokens or weights"
        );
        ensure!(
            matches!(h.purpose.as_str(), "shadow" | "candidate")
                && matches!(
                    (h.kind.as_str(), h.layers.len()),
                    ("linear", 1) | ("mlp", 2)
                )
                && (1..=64).contains(&h.max_k)
                && (0.0..=1.0).contains(&h.threshold)
                && h.data.len() == 64
                && h.seeds.len() >= 3,
            "invalid bundle"
        );
        ensure!(
            h.mean.len() == n
                && h.scale.len() == n
                && h.scale.iter().all(|x| x.is_finite() && *x > 0.)
                && h.mean.iter().chain(&h.calibration).all(|x| x.is_finite()),
            "invalid normalization"
        );
        let mut width = n;
        for l in &h.layers {
            ensure!(
                l.inputs == width
                    && !l.rows.is_empty()
                    && l.rows
                        .iter()
                        .all(|r| { r.len() == width + 1 && r.iter().all(|x| x.is_finite()) }),
                "invalid weights"
            );
            width = l.rows.len();
        }
        ensure!(width == 1, "expected one output");
        Ok(h)
    }
    /// The newest valid version. A damaged one falls back to `previous`, and says so.
    pub fn load(dir: &Path) -> Result<(Self, Option<String>)> {
        match Self::read(dir) {
            Ok(h) => Ok((h, None)),
            Err(e) => {
                let old = Self::read(&dir.join("previous"))
                    .ok()
                    .with_context(|| format!("no valid bundle: {e:#}"))?;
                Ok((old, Some(format!("using previous bundle: {e:#}"))))
            }
        }
    }
    pub fn active(&self) -> bool {
        self.purpose == "candidate"
    }
    pub fn score(&self, row: &[f32; NAMES.len()]) -> Option<f32> {
        let mut x: Vec<f32> = row
            .iter()
            .zip(self.mean.iter().zip(&self.scale))
            .map(|(v, (m, s))| (v - m) / s)
            .collect();
        for (i, l) in self.layers.iter().enumerate() {
            x = l
                .rows
                .iter()
                .map(|r| r.iter().zip(&x).map(|(w, x)| w * x).sum::<f32>() + r[l.inputs])
                .map(|v| {
                    if i + 1 < self.layers.len() {
                        v.max(0.)
                    } else {
                        v
                    }
                })
                .collect();
        }
        let logit = self.calibration[0] * x[0] + self.calibration[1];
        let p = 1. / (1. + (-logit).exp());
        p.is_finite().then_some(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn save(dir: &Path, v: &Value) {
        std::fs::create_dir_all(dir).unwrap();
        let s = v.to_string();
        std::fs::write(dir.join("bundle.json"), &s).unwrap();
        std::fs::write(dir.join("bundle.sha256"), sha(&s)).unwrap();
    }

    #[test]
    fn damaged_and_foreign_bundles_are_refused() {
        let n = NAMES.len();
        let dir = std::env::temp_dir().join(format!("routing-head-{}", std::process::id()));
        let mut row = vec![0.; n + 1];
        row[0] = 2.;
        let good = json!({"version":1,"kind":"linear","features":NAMES,"tokens":TOKENS,
            "encoder":decision::MODEL,"tokenizer":decision::TOKENIZER,"mean":vec![0.;n],
            "scale":vec![1.;n],"layers":[{"inputs":n,"rows":[row]}],"calibration":[1.,0.],
            "threshold":0.5,"max_k":8,"purpose":"shadow","data":"0".repeat(64),"seeds":[1,2,3]});
        save(&dir, &good);
        let (h, note) = Head::load(&dir).unwrap();
        assert!(note.is_none() && !h.active());
        let mut x = [0.; NAMES.len()];
        assert_eq!(h.score(&x), Some(0.5));
        x[0] = 1.;
        assert!((h.score(&x).unwrap() - 0.880797).abs() < 1e-6);
        x[0] = f32::NAN;
        assert_eq!(h.score(&x), None);
        for (key, value) in [
            ("mean", json!(vec![0.; n - 1])),
            ("features", json!(["other"])),
            ("encoder", json!("x")),
            ("purpose", json!("default")),
            ("seeds", json!([1])),
            ("layers", json!([{"inputs":n,"rows":[[0.0]]}])),
        ] {
            let mut bad = good.clone();
            bad[key] = value;
            save(&dir, &bad);
            assert!(Head::load(&dir).is_err(), "{key}");
        }
        // A wrong checksum switches to the last valid version and reports it.
        save(&dir.join("previous"), &good);
        save(&dir, &good);
        std::fs::write(dir.join("bundle.json"), "{}").unwrap();
        let (_, note) = Head::load(&dir).unwrap();
        assert!(note.unwrap().contains("checksum"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
