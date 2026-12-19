//! Native measurement only. A fixed synthetic question exercises the accepted
//! prompt. The observer has no tool, journal, event or transcript handle.
use super::local::{PrivateChannel, PrivateTicket};
use super::*;
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

type History = Arc<Mutex<HashMap<String, VecDeque<Duration>>>>;

#[derive(Clone)]
pub(crate) struct Observer {
    channel: PrivateChannel,
    history: History,
    #[cfg(test)]
    results: Arc<Mutex<Vec<(Duration, bool)>>>,
    #[cfg(test)]
    force: bool,
}

impl Observer {
    pub(super) fn new(channel: PrivateChannel) -> Self {
        Self {
            channel,
            history: History::default(),
            #[cfg(test)]
            results: Default::default(),
            #[cfg(test)]
            force: false,
        }
    }
}

pub(crate) struct Snapshot {
    observer: Observer,
    req: Value,
    ticket: PrivateTicket,
}

impl Backend {
    pub(crate) fn capture_probe(&self, req: &Value, deadline: Option<Instant>) -> Option<Snapshot> {
        let observer = self.observer.as_ref()?;
        let profile = self.adapter.profile().ok()?;
        for key in ["private_group", "raw_pair"] {
            profile.caps.require(key).ok()?;
        }
        if !self.is_native()
            || req["cache_prompt"] == false
            || !req["swarm_pair"].is_null()
            || req["native_checkpoint"] == true
            || req.get("h20_side").is_some()
        {
            return None;
        }
        let limit = Instant::now() + Duration::from_secs(60);
        let ticket = observer
            .channel
            .bind(req, deadline.unwrap_or(limit).min(limit))?;
        Some(Snapshot {
            observer: observer.clone(),
            req: req.clone(),
            ticket,
        })
    }
}

impl Snapshot {
    pub(crate) fn current(&self, db: &Store, s: &session::State) -> bool {
        let m = &self.req["metadata"];
        m["session_id"] == db.id
            && m["branch_id"] == db.branch
            && m["turn_id"] == s.turn
            && m["snapshot_id"] == workspace::fingerprint(&s.tree)
    }

    fn measure(mut self, stop: Arc<AtomicBool>) -> Option<()> {
        let channel = &self.observer.channel;
        self.req["cache_prompt"] = json!(false);
        self.req["chat_template_kwargs"] = json!({"enable_thinking":false});
        self.req.as_object_mut()?.remove("reasoning_effort");
        let mut rendered: [String; 4] = Default::default();
        for (i, p) in rendered.iter_mut().enumerate() {
            if stop.load(Ordering::Acquire) {
                return None;
            }
            let active = if i == 1 { "beta" } else { "alpha" };
            let noise = if i == 2 { "beta" } else { "alpha" };
            let (a, b) = if i == 3 {
                ("slot", "key")
            } else {
                ("key", "slot")
            };
            let text = format!(
                "Separate Python exercise. Choose A or B.\nalpha.py | def load(*, key): ...\nbeta.py | def load(*, slot): ...\nlog.py | from {noise} import audit\nclient.py | from {active} import load\nWhich call binds in client.py?\nA) load({a}=1)\nB) load({b}=1)"
            );
            self.req["messages"]
                .as_array_mut()?
                .push(json!({"role":"user","content":text}));
            *p = channel.render(&self.req)?;
            self.req["messages"].as_array_mut()?.pop();
        }
        channel.score(self.ticket, rendered.each_ref().map(String::as_str), stop)
    }
}

struct Pending {
    snap: Snapshot,
    until: Option<Instant>,
    stop: Arc<AtomicBool>,
}
tokio::task_local! { static WINDOW: RefCell<Option<Pending>>; }

struct Cancel(Arc<AtomicBool>);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

pub(crate) async fn observe<F: Future>(
    snap: Option<Snapshot>,
    until: Option<Instant>,
    cancel: &Path,
    work: F,
) -> F::Output {
    let Some(snap) = snap else { return work.await };
    let guard = Cancel(Arc::default());
    let pending = Pending {
        snap,
        until,
        stop: guard.0.clone(),
    };
    let run = WINDOW.scope(RefCell::new(Some(pending)), work);
    tokio::pin!(run);
    loop {
        tokio::select! {
            biased;
            result=&mut run => return result,
            _=tokio::time::sleep(Duration::from_millis(5)) => {
                if live::stale() || cancel.exists() {
                    guard.0.store(true,Ordering::Release);
                    return run.await;
                }
            }
        }
    }
}

pub(crate) struct Window {
    key: String,
    history: History,
    start: Instant,
    _cancel: Cancel,
}
impl Drop for Window {
    fn drop(&mut self) {
        self._cancel.0.store(true, Ordering::Release);
        if let Ok(mut map) = self.history.lock() {
            if map.len() >= 64 && !map.contains_key(&self.key) {
                map.clear();
            }
            let values = map.entry(self.key.clone()).or_default();
            if values.len() == 100 {
                values.pop_front();
            }
            values.push_back(self.start.elapsed());
        }
    }
}

fn enough(
    history: &VecDeque<Duration>,
    elapsed: Duration,
    budget: Duration,
    p95: Duration,
) -> bool {
    let Some(need) = p95.checked_add(Duration::from_millis(20)) else {
        return false;
    };
    let mut left: Vec<_> = history
        .iter()
        .filter_map(|t| t.checked_sub(elapsed))
        .collect();
    left.sort_unstable();
    budget > need && left.len() >= 10 && left[left.len().div_ceil(10) - 1] > need
}

pub(crate) fn dispatched(check: &str, prepared: bool) -> Option<Window> {
    let Pending { snap, stop, until } = WINDOW.try_with(|v| v.take()).ok()??;
    let key = format!("{}-{check}-{prepared}", snap.req["metadata"]["snapshot_id"]);
    let history = snap.observer.history.clone();
    let window = Window {
        key,
        history,
        start: Instant::now(),
        _cancel: Cancel(stop.clone()),
    };
    let p95 = std::env::var("CRIMSON_PROBE4_P95_NS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|n| *n > 0);
    let budget = until.map_or(Duration::ZERO, |t| {
        t.saturating_duration_since(Instant::now())
    });
    let eligible = p95.is_some_and(|n| {
        !stop.load(Ordering::Acquire)
            && window
                .history
                .lock()
                .ok()
                .and_then(|m| {
                    m.get(&window.key)
                        .map(|h| enough(h, window.start.elapsed(), budget, Duration::from_nanos(n)))
                })
                .unwrap_or(false)
    });
    #[cfg(test)]
    let eligible = eligible || snap.observer.force;
    if eligible {
        tokio::task::spawn_blocking(move || {
            #[cfg(test)]
            let (results, start) = (snap.observer.results.clone(), Instant::now());
            let _ok = snap.measure(stop).is_some();
            #[cfg(test)]
            results.lock().unwrap().push((start.elapsed(), _ok));
        });
    }
    Some(window)
}

#[test]
fn lower_decile_needs_evidence_and_reserve() {
    let ms = Duration::from_millis;
    let mut h = VecDeque::from(vec![ms(501); 9]);
    assert!(!enough(&h, ms(0), ms(500), ms(280)));
    h.push_back(ms(501));
    assert!(enough(&h, ms(200), ms(301), ms(280)));
    assert!(!enough(&h, ms(201), ms(301), ms(280)));
    assert!(!enough(&h, ms(0), ms(300), ms(280)));
    h[0] = ms(199);
    assert!(!enough(&h, ms(200), ms(301), ms(280)));
}

#[test]
fn public_fork_cannot_authorize_private_work() {
    let config = json!({"seqs":1,"seq_ctx":262144,"ngram":{"primary_sha256":registry::PRIMARY},"h20_side":true});
    for (native, replay, declared, known, allowed) in [
        (true, false, false, true, false),
        (false, false, true, true, false),
        (true, true, true, true, false),
        (true, false, true, false, false),
        (true, false, true, true, true),
    ] {
        let mut c = config.clone();
        if !known {
            c["ngram"]["primary_sha256"] = json!("foreign");
        }
        let mut meta = json!({"capabilities":{"schema":1,"fork":true}});
        if declared {
            meta["capabilities"]["raw_pair"] = json!(true);
            meta["capabilities"]["private_group"] = json!(true);
        }
        let caps =
            capabilities::Capabilities::new(Format::Engine, &c, &meta, native, replay).unwrap();
        for key in ["private_group", "raw_pair"] {
            assert_eq!(caps.require(key).is_ok(), allowed);
        }
    }
}

#[tokio::test]
#[ignore = "guarded XTX, sandbox and private output directory"]
async fn real_check_windows() -> Result<()> {
    let dir = PathBuf::from(std::env::var("PROBE4_TEST_OUT")?);
    fs::create_dir(&dir)?;
    let obj = workspace::Objects(dir.clone());
    let mut tree = workspace::Tree::new();
    let mut worker = None;
    let args = "--ctx 262144 --kv q8 --spec 2 --no-suffix --hash-weights --offline"
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let mut backend = Backend::spawn(args, None, &mut worker)?;
    let cfg = backend.config().await?;
    ensure!(cfg["h20_side"] == true);
    let mut staging = check::Staging::default();
    for loops in [10, 20_000_000] {
        let suite = format!(
            "import unittest\nclass Test(unittest.TestCase):\n    def test_squares(self):\n        n={loops}\n        self.assertEqual(sum(i*i for i in range(n)), n*(n-1)*(2*n-1)//6)\n"
        );
        tree.insert("test_sum.py".into(), obj.put(suite)?);
        let req = json!({"model":chat_model(&cfg),"temperature":0.0,"max_tokens":128,"messages":[{"role":"user","content":format!("Ignore padding.{}\nSay hello.", " pad".repeat(4096))}],
            "metadata":{"session_id":"fixture","branch_id":"main","request_id":"anchor","snapshot_id":workspace::fingerprint(&tree),"turn_id":1},
            "chat_template_kwargs":{"enable_thinking":false}});
        let original = backend.complete(&req).await?;
        let results = backend.observer.as_ref().unwrap().results.clone();
        for rep in 0..15 {
            let strategy = match rep {
                0..10 => "history",
                10 | 14 => "never",
                11 => "always",
                _ => "adaptive",
            };
            let prepared = rep >= 13;
            let worker = if prepared {
                Some(check::Prepared::start(&obj, &tree, &staging)?)
            } else {
                None
            };
            let deadline = Some(Instant::now() + Duration::from_secs(10));
            let mut snap = backend
                .capture_probe(&req, deadline)
                .context("private capability not bound")?;
            snap.observer.force = strategy == "always";
            let prior = results.lock().unwrap().len();
            let check = check::run(
                &obj,
                &tree,
                &[],
                "python",
                check::Local {
                    staging: &mut staging,
                    prepared: worker,
                },
            );
            let out = observe(
                (strategy != "never").then_some(snap),
                deadline,
                &dir.join("cancel"),
                check,
            )
            .await?;
            ensure!(
                out["valid"] == true
                    && out["passed"] == true
                    && out["snapshot"] == workspace::fingerprint(&tree)
            );
            // Only the test waits here, after the unchanged tool has returned.
            let expected = strategy == "always" || (rep == 12 && loops > 10);
            if expected {
                tokio::time::timeout(Duration::from_secs(3), async {
                    while results.lock().unwrap().len() == prior {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
                .await?;
            }
            let last = results.lock().unwrap().get(prior).copied();
            println!(
                "{}",
                json!({"rep":rep,"mode":strategy,"prepared":prepared,"iterations":loops,
                "duration_ms":out["duration_ms"],"started":last.is_some(),"complete":last.is_some_and(|v|v.1),
                "worker_us":last.map(|v|v.0.as_micros())})
            );
            assert_eq!(last.is_some(), expected);
            if expected && loops > 10 {
                assert!(last.unwrap().1);
            }
        }
        let resumed = backend.complete(&req).await?;
        assert_eq!(original.text, resumed.text);
    }
    drop(backend);
    worker.unwrap().join().unwrap();
    Ok(())
}
