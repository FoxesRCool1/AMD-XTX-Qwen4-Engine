//! M33. Exercise actual lanes, workspace checks and joins against a private
//! scripted router. A second connection observes the same worker at one seat.
use super::*;
use axum::{Router, body::Bytes, http::Uri};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

const SOURCE: &str = "def add(a, b):\n    return a - b\n";
const TEST: &str = "import unittest\nfrom calc import add\nclass Test(unittest.TestCase):\n    def test_add(self): self.assertEqual(add(2, -3), -1)\n";

struct Worker {
    seats: AtomicUsize,
    barrier: tokio::sync::Barrier,
    calls: Mutex<Vec<(char, Value)>>,
}

fn tool(name: &str, args: Value) -> Value {
    json!({"content":"","tool_calls":[{"id":name,
        "function":{"name":name,"arguments":args.to_string()}}]})
}

impl Worker {
    async fn respond(&self, uri: Uri, body: Bytes) -> String {
        let n = self.seats.load(Ordering::Acquire);
        if uri.path() == "/v1/models" {
            return json!({"data":[{"id":"private","meta":{
            "chat_protocol":"amd-engine-chat-v1","engine":{
                "seqs":n,"seq_ctx":32768,"kv_hot":32768,"isolated_swarm":true,
                "park":3,"park_budget_bytes":1048576,"checkpoint_capacity_bytes":1048576,
                "resident_host_kv_bytes":0,"host_cache_budget_bytes":null,
                "prefill_scratch_bytes":4,"ngram":{"mapped_bytes":20},
                "resources":{"schema":1,"device":{"bytes":100},"bar":{"bytes":5},
                 "host":{"bytes":10},"device_keep":8,"device_free":16,
                 "ram_available":34359738368u64}
            }}}]})
            .to_string();
        }
        let req: Value = serde_json::from_slice(&body).unwrap();
        match uri.path() {
            "/apply-template" => return json!({"prompt":req["messages"].to_string()}).to_string(),
            "/tokenize" => {
                return json!({"tokens":req["content"].as_str().unwrap().as_bytes()}).to_string();
            }
            "/v1/chat/completions" => {}
            _ => panic!("unexpected route {uri}"),
        }
        let role = req["metadata"]["branch_id"]
            .as_str()
            .unwrap()
            .chars()
            .last()
            .unwrap();
        let ordinal = {
            let mut calls = self.calls.lock().unwrap();
            calls.push((role, req.clone()));
            calls.iter().filter(|(r, _)| *r == role).count()
        };
        let message = match (role, ordinal) {
            ('P', 1) => json!({"content":"Preserve addition for negative integers."}),
            ('C', 1) | ('P', 2) => json!({"content":"APPROVE"}),
            ('A' | 'B', 1) => {
                if n == 2 {
                    // Neither lane can finish before the other arrives.
                    tokio::time::timeout(Duration::from_secs(3), self.barrier.wait())
                        .await
                        .unwrap();
                }
                tool("read_range", json!({"path":"calc.py"}))
            }
            ('A' | 'B', 2) => {
                let last = req["messages"].as_array().unwrap().last().unwrap();
                let read: Value = serde_json::from_str(last["content"].as_str().unwrap()).unwrap();
                assert!(read["preview"].as_str().unwrap().contains("return a - b"));
                let change = if role == 'A' {
                    json!({"path":"calc.py","version":read["version"],"old":"a - b","new":"a + b"})
                } else {
                    json!({"path":"test_calc.py","version":"new","old":"","new":TEST})
                };
                tool("apply_patch", change)
            }
            ('A' | 'B', 3) => json!({"content":"Ready"}),
            _ => panic!("unexpected {role} request {ordinal}"),
        };
        let finish = if message["tool_calls"].is_array() {
            "tool_calls"
        } else {
            "stop"
        };
        json!({"choices":[{"message":message,"finish_reason":finish}],
            "usage":{"completion_tokens":8,"prompt_tokens_details":{"cached_tokens":0}},
            "timings":{"cache_memory":{"peak_bytes":0,"total_bytes":0},"park_refused":false}
        })
        .to_string()
    }
}

#[tokio::test]
#[ignore = "requires Bubblewrap, four CPUs and more than 8 GiB available RAM"]
async fn m33_private_paired_then_serial() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("m33-{}-{}", std::process::id(), stamp()));
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let root = dir.join("project");
    fs::create_dir(&root)?;
    fs::write(root.join("calc.py"), SOURCE)?;
    let worker = Arc::new(Worker {
        seats: AtomicUsize::new(2),
        barrier: tokio::sync::Barrier::new(2),
        calls: Default::default(),
    });
    let server = worker.clone();
    let router = Router::new().fallback(move |uri: Uri, body: Bytes| {
        let server = server.clone();
        async move { server.respond(uri, body).await }
    });
    let mut opt = invocation::defaults();
    opt.stream = false;
    opt.policy.edit = true;
    opt.policy.check = Some("python".into());
    opt.per_call = 256;
    opt.seconds = 20;
    let mut candidate = None;
    for seats in [2, 1] {
        let name = format!("job{seats}");
        let (mut db, mut s) = Store::open_at(
            &dir.join(&name),
            &root,
            &name,
            true,
            Projection::Current,
            None,
            &mut |_| {},
        )?;
        let mut backend = Backend::native(router.clone());
        let joined = Job {
            db: &mut db,
            s: &mut s,
            backend: &mut backend,
            opt: &opt,
        }
        .swarm(&root, "Fix add", true)
        .await?;
        let report = &joined["report"];
        assert_eq!(report["width"], seats);
        assert_eq!(report["red"]["passed"], false);
        assert_eq!(report["green"]["passed"], true);
        assert_eq!(report["final"]["passed"], true);
        assert_eq!(joined["status"]["current"], true);
        assert_eq!(fs::read_to_string(root.join("calc.py"))?, SOURCE);
        assert!(!root.join("test_calc.py").exists());
        let tree = db.settled()?.1.tree;
        assert_eq!(tree, s.tree);
        if let Some(first) = candidate.replace(tree) {
            assert_eq!(first, s.tree);
        }
        let calls = std::mem::take(&mut *worker.calls.lock().unwrap());
        let order: String = calls.iter().map(|(r, _)| r).collect();
        assert_eq!(order.len(), 9);
        let mut group = None;
        for (role, req) in calls {
            if role == 'B' {
                assert!(!req.to_string().contains("return a + b"));
            }
            if seats == 2 && matches!(role, 'A' | 'B') {
                let pair = &req["swarm_pair"];
                assert_eq!(pair["role"], role.to_string());
                let id = pair["group"].as_str().unwrap();
                assert_eq!(group.get_or_insert(id.to_owned()), id);
            } else {
                assert!(req.get("swarm_pair").is_none());
            }
        }
        if seats == 2 {
            assert!(matches!(&order[1..3], "AB" | "BA"));
            worker.seats.store(1, Ordering::Release);
            assert!(
                backend.config().await.is_err(),
                "stale paired binding accepted"
            );
        } else {
            assert_eq!(order, "PAAABBBCP");
        }
        println!(
            "{}",
            json!({"seats":seats,"width":report["width"],"order":order,
            "snapshot":joined["status"]["snapshot"],"checks":["red","green","green"]})
        );
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}
