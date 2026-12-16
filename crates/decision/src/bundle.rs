use crate::{
    Encoder, Features, Input, MODEL, PLE, QWEN, REV, Result, SCHEMA, TEMPLATE, TOKENIZER, checked,
    sha,
};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u8,
    kind: String,
    dtype: String,
    schema: String,
    engine: String,
    ple: String,
    template: String,
    encoder: String,
    tokenizer: String,
    revision: String,
    actions: Vec<String>,
    seconds: u32,
    weights: String,
    median: Vec<f32>,
    mean: Vec<f32>,
    scale: Vec<f32>,
    calibration: String,
    approved: Vec<String>,
    purpose: String,
    fallback: String,
    plan: String,
}

pub struct Bundle {
    meta: Manifest,
    weights: Vec<f32>,
    encoder: std::sync::Arc<Encoder>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Decision {
    pub success: Vec<f32>,
    pub seconds: Vec<f32>,
    pub proposal: String,
    pub eligible: bool,
    pub truncated: [bool; 2],
}

impl Bundle {
    pub fn load(dir: &Path, assets: &Path) -> Result<Self> {
        let mut bytes = Vec::new();
        std::fs::File::open(dir.join("manifest.json"))
            .map_err(|e| e.to_string())?
            .take(32769)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() > 32768 {
            return Err("oversized manifest".into());
        }
        let m: Manifest = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        let ngram = m.kind == "ngram";
        let mlp = m.kind == "blink-mlp";
        if m.version != 1
            || !matches!(m.kind.as_str(), "blink-linear" | "ngram" | "blink-mlp")
            || m.dtype != "F32LE"
            || m.schema != sha(SCHEMA.as_bytes())
            || m.template != TEMPLATE
            || m.engine != QWEN
            || m.ple != PLE
            || m.encoder != MODEL
            || m.tokenizer != TOKENIZER
            || m.revision != REV
            || !(m.actions == ["off", "low", "high"]
                || m.actions == ["off", "low", "high", "xhigh"])
            || !(1..=86400).contains(&m.seconds)
            || m.calibration != "identity"
            || m.fallback != "high"
            || !matches!(m.purpose.as_str(), "diagnostic" | "candidate")
            || m.plan.len() != 64
            || !m.plan.bytes().all(|b| b.is_ascii_hexdigit())
            || m.approved
                .iter()
                .any(|a| !matches!(a.as_str(), "low" | "off"))
            || (m.purpose == "diagnostic" && !m.approved.is_empty())
            || [&m.mean, &m.scale, &m.median]
                .iter()
                .any(|s| s.len() != 32 || s.iter().any(|x| !x.is_finite()))
            || m.scale.iter().any(|x| *x <= 0.)
            || m.median.iter().any(|x| *x < 0.)
        {
            return Err("incompatible bundle".into());
        }
        let k = m.actions.len();
        let size = if mlp {
            545 * 64 + 65 * 2 * k
        } else {
            545 * 2 * k
        };
        let raw = checked(&dir.join("weights.bin"), 4 * size as u64, &m.weights)?;
        let weights: Vec<_> = raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        if weights.iter().any(|x| !x.is_finite()) {
            return Err("invalid weights".into());
        }
        Ok(Self {
            meta: m,
            weights,
            encoder: if ngram {
                Encoder::Ngram.into()
            } else {
                Encoder::shared(assets)?
            },
        })
    }
    pub fn features(&self, input: &Input) -> Result<Features> {
        self.encoder.encode(input)
    }
    pub fn candidate(&self) -> bool {
        self.meta.purpose == "candidate"
    }
    pub fn score(&self, f: &Features) -> Result<Decision> {
        if f.values.len() != 544 {
            return Err("dimension".into());
        }
        let m = &self.meta;
        let mut x: Vec<_> = f.values[..512].iter().map(|x| x.unwrap_or(0.)).collect();
        for j in 0..32 {
            let raw = f.values[512 + j].unwrap_or(m.median[j]);
            let v = if matches!(j,0|1|8..=11|16|18..=30) {
                raw.ln_1p()
            } else {
                raw
            };
            x.push(if j >= 24 {
                0.
            } else {
                (v - m.mean[j]) / m.scale[j]
            });
        }
        let dense = |x: &[f32], w: &[f32]| -> Vec<f32> {
            w.chunks_exact(x.len() + 1)
                .map(|row| x.iter().zip(row).map(|(a, b)| a * b).sum::<f32>() + row[x.len()])
                .collect()
        };
        let mlp = m.kind == "blink-mlp";
        let outputs = if mlp {
            let (a, b) = self.weights.split_at(545 * 64);
            let mut hidden = dense(&x, a);
            for h in &mut hidden {
                *h = h.max(0.);
            }
            dense(&hidden, b)
        } else {
            dense(&x, &self.weights)
        };
        if !outputs.iter().all(|x| x.is_finite()) {
            return Err("nonfinite prediction".into());
        }
        let k = m.actions.len();
        let sigmoid = |s: f32| 1. / (1. + (-s).exp());
        let success: Vec<_> = outputs[..k].iter().copied().map(sigmoid).collect();
        let horizon = m.seconds as f32;
        let seconds: Vec<_> = outputs[k..]
            .iter()
            .map(|&x| {
                if mlp {
                    sigmoid(x) * horizon
                } else {
                    x.clamp(0., horizon)
                }
            })
            .collect();
        let mut best = 2;
        for i in 0..2 {
            if success[i] >= success[2] && seconds[i] < seconds[best] {
                best = i;
            }
        }
        let eligible = m.approved.contains(&m.actions[best]) && f.values[543] == Some(1.);
        Ok(Decision {
            success,
            seconds,
            proposal: m.actions[best].clone(),
            eligible,
            truncated: f.truncated,
        })
    }
}
