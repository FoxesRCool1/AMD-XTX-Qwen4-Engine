//! Exact cosine search. Every tool has two vectors: what it is, and how people ask for it.
use crate::{Entry, sha};
use decision::Encoder;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

pub const DIM: usize = 256;

pub fn blink_space() -> String {
    sha(serde_json::json!([
        decision::REV,
        decision::MODEL,
        decision::TOKENIZER,
        "int8-mean-first-last-128-l2",
        DIM
    ])
    .to_string())
}
const ROWS: usize = 2;
const INTENTS: usize = 3;

#[derive(Default, Clone)]
pub struct Vectors {
    ids: Vec<String>,
    keys: Vec<String>,
    data: Vec<f32>,
}

fn unit(mut v: Vec<f32>) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0. {
        v.iter_mut().for_each(|x| *x /= norm);
    }
    v
}

impl Vectors {
    /// `old` supplies the rows of every unchanged tool. Returns how many were reused.
    pub fn build(
        entries: &BTreeMap<String, Arc<Entry>>,
        encoder: &Encoder,
        identity: &str,
        old: &Vectors,
    ) -> (Self, usize) {
        let known: HashMap<_, _> = old.keys.iter().enumerate().map(|(i, k)| (k, i)).collect();
        let mut out = Self::default();
        let mut reused = 0;
        for (id, e) in entries {
            let key = sha(
                serde_json::json!([identity, e.hash, e.intents, e.synonyms, "rows-1"]).to_string(),
            );
            if let Some(&i) = known.get(&key) {
                let at = i * ROWS * DIM;
                out.data.extend_from_slice(&old.data[at..at + ROWS * DIM]);
                reused += 1;
            } else {
                let name = e.name.replace(['_', '-'], " ");
                let what = encoder
                    .embed(&format!(
                        "{name}. {} {}",
                        e.description,
                        e.synonyms.join(", ")
                    ))
                    .0;
                // The centre of a few requests. More examples cannot add more rows.
                let mut ask = vec![0.; DIM];
                for s in e.intents.iter().take(INTENTS) {
                    for (a, b) in ask.iter_mut().zip(encoder.embed(s).0) {
                        *a += b;
                    }
                }
                let ask = if e.intents.is_empty() {
                    what.clone()
                } else {
                    unit(ask)
                };
                out.data.extend(what);
                out.data.extend(ask);
            }
            out.ids.push(id.clone());
            out.keys.push(key);
        }
        (out, reused)
    }

    pub fn search(&self, query: &[f32], allow: impl Fn(&str) -> bool) -> Vec<(String, f64)> {
        if query.len() != DIM || query.iter().all(|x| *x == 0.) {
            return vec![];
        }
        let dot = |row: &[f32]| row.iter().zip(query).map(|(a, b)| a * b).sum::<f32>();
        let mut hits: Vec<_> = self
            .ids
            .iter()
            .zip(self.data.chunks_exact(ROWS * DIM))
            .filter(|(id, _)| allow(id))
            .map(|(id, rows)| {
                let best = rows.chunks_exact(DIM).map(dot).fold(f32::MIN, f32::max);
                (id.clone(), best as f64)
            })
            .filter(|(_, s)| s.is_finite())
            .collect();
        hits.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        hits
    }
    pub fn bytes(&self) -> usize {
        self.data.len() * size_of::<f32>()
    }
}

enum Work {
    Query(String, mpsc::SyncSender<Vec<f32>>),
    Build(
        BTreeMap<String, Arc<Entry>>,
        Vectors,
        mpsc::SyncSender<(Vectors, usize)>,
    ),
}

/// The encoder on one CPU thread. A slow or missing encoder costs the caller its wait, once.
pub struct Worker {
    sender: mpsc::SyncSender<Work>,
    ready: mpsc::Receiver<Result<(), String>>,
    state: Option<Result<(), String>>,
    pub queries: u64,
}

impl Worker {
    /// `None` uses the character n-gram encoder, which needs no files. Tests only.
    pub fn start(assets: Option<PathBuf>) -> std::io::Result<Self> {
        let (sender, work) = mpsc::sync_channel::<Work>(1);
        let (tell, ready) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("tool-encoder".into())
            .spawn(move || {
                let (encoder, identity) = match &assets {
                    None => (Ok(Arc::new(Encoder::Ngram)), "ngram".to_owned()),
                    Some(dir) => (Encoder::shared(dir), blink_space()),
                };
                let encoder = match encoder {
                    Ok(e) => e,
                    Err(e) => {
                        let _ = tell.send(Err(e));
                        return;
                    }
                };
                let _ = tell.send(Ok(()));
                while let Ok(item) = work.recv() {
                    match item {
                        Work::Query(text, out) => {
                            let _ = out.try_send(encoder.embed(&text).0);
                        }
                        Work::Build(entries, old, out) => {
                            let _ =
                                out.try_send(Vectors::build(&entries, &encoder, &identity, &old));
                        }
                    }
                }
            })?;
        Ok(Self {
            sender,
            ready,
            state: None,
            queries: 0,
        })
    }
    /// Takes requests and never answers, as long as the second value lives. A real encoder with a
    /// wait of zero is no substitute: its answer can still be there in time.
    #[cfg(test)]
    pub(crate) fn silent() -> (Self, impl Sized) {
        let (sender, work) = mpsc::sync_channel(1);
        let worker = Self {
            sender,
            ready: mpsc::sync_channel(0).1,
            state: Some(Ok(())),
            queries: 0,
        };
        (worker, work)
    }
    fn up(&mut self, wait: Duration) -> Result<(), String> {
        if self.state.is_none() {
            match self.ready.recv_timeout(wait) {
                Ok(state) => self.state = Some(state),
                Err(mpsc::RecvTimeoutError::Timeout) => return Err("encoder still loading".into()),
                Err(_) => self.state = Some(Err("encoder stopped".into())),
            }
        }
        self.state.clone().unwrap()
    }
    fn ask<T>(
        &mut self,
        work: impl FnOnce(mpsc::SyncSender<T>) -> Work,
        wait: Duration,
    ) -> Result<T, String> {
        let end = Instant::now() + wait;
        self.up(wait)?;
        let (tx, rx) = mpsc::sync_channel(1);
        self.sender
            .try_send(work(tx))
            .map_err(|_| "encoder busy or stopped")?;
        rx.recv_timeout(end.saturating_duration_since(Instant::now()))
            .map_err(|_| "encoder timeout".into())
    }
    pub fn query(&mut self, text: &str, wait: Duration) -> Result<Vec<f32>, String> {
        self.queries += 1;
        self.ask(|tx| Work::Query(text.into(), tx), wait)
    }
    pub fn build(
        &mut self,
        entries: &BTreeMap<String, Arc<Entry>>,
        old: &Vectors,
        wait: Duration,
    ) -> Result<(Vectors, usize), String> {
        self.ask(|tx| Work::Build(entries.clone(), old.clone(), tx), wait)
    }
}
