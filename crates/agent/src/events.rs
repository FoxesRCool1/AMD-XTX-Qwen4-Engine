//! Optional, backpressured view of the existing job. No independent task runner.
use super::*;
use std::cell::Cell;
use tokio::sync::mpsc;

pub struct Feed {
    pub sender: mpsc::Sender<Value>,
    pub revision: i64,
    seq: Cell<u64>,
}
impl Feed {
    pub fn new(revision: i64) -> (Self, mpsc::Receiver<Value>) {
        let (sender, rx) = mpsc::channel(64);
        (
            Self {
                sender,
                revision,
                seq: Cell::new(0),
            },
            rx,
        )
    }
}
tokio::task_local! {pub static FEED:Feed;}

pub async fn emit(meta: &Value, kind: &str, data: impl FnOnce() -> Value) {
    let Ok(tx) = FEED.try_with(|b| b.sender.clone()) else {
        return;
    };
    if let Ok(permit) = tx.reserve().await {
        FEED.with(|bus| {
            let seq = bus.seq.get() + 1;
            bus.seq.set(seq);
            permit.send(
                json!({"schema":1,"seq":seq,"revision":bus.revision,"event":kind,
                "session":meta["session_id"],"turn":meta["turn_id"],"branch":meta["branch_id"],
                "request":meta["request_id"],"data":data()}),
            );
        })
    }
}
pub async fn tool(db: &Store, s: &session::State, c: &wire::Call, out: Option<&Value>) {
    if FEED.try_with(|_| ()).is_err() {
        return;
    }
    let meta = json!({"session_id":db.id,"branch_id":db.branch,"turn_id":s.turn,"request_id":c.id});
    emit(
        &meta,
        if out.is_some() {
            "tool_end"
        } else {
            "tool_start"
        },
        || json!({"name":c.name,"output":out}),
    )
    .await;
}

pub async fn step(chat: &mut chat::Chat, line: &str, seq: &mut u64) -> Result<()> {
    let (feed, mut rx) = Feed::new(chat.db.head);
    feed.seq.set(*seq);
    let mut request = Value::Null;
    let cancel = chat.db.cancel.clone();
    let mut lost = None;
    let mut print = |e: Value| {
        *seq = e["seq"].as_u64().unwrap();
        request = e["request"].clone();
        // Nobody reads any more. Close the turn like any other cancelled one.
        if let Err(e) = say(e)
            && lost.is_none()
        {
            lost = Some(e);
            let _ = fs::write(&cancel, "cancel");
        }
    };
    let result = {
        let work = FEED.scope(feed, async {
            if live::accepts(line)
                && let Some(mut input) = chat.lines.rx.take()
            {
                let out = live::execute(chat, line, &mut input).await;
                chat.lines.rx = Some(input);
                out
            } else {
                chat.execute("chat", line, None, false).await
            }
        });
        tokio::pin!(work);
        loop {
            tokio::select! {
                Some(e)=rx.recv()=>print(e),
                result=&mut work=>{
                    while let Ok(e)=rx.try_recv(){print(e)}
                    break result
                }
            }
        }
    };
    *seq += 1;
    if result.is_err() {
        chat.recover()?
    }
    let mut row = json!({"schema":1,"seq":seq,"revision":chat.db.head,"session":chat.db.id,
        "branch":chat.db.branch,"turn":chat.s.turn,"request":request});
    match result {
        Ok(data) => {
            row["event"] = json!("result");
            row["data"] = data;
        }
        Err(e) => {
            row["event"] = json!("error");
            row["error"] = json!(format!("{e:#}"));
        }
    }
    lost.map_or_else(|| say(row), Err)
}

pub fn metrics(r: &wire::Reply, wall: f64) -> Value {
    let t = &r.timings;
    let rate = |n: &Value, seconds: Option<f64>| -> Option<f64> {
        Some(n.as_u64()? as f64 / seconds.filter(|s| *s > 0.)?)
    };
    let seconds = |key: &str| t[key].as_f64().map(|ms| ms / 1000.);
    let n = &r.usage["completion_tokens"];
    let confirmed = t["predicted_n"] == *n;
    json!({"output":n,"input":r.usage["prompt_tokens"],"used":r.usage["total_tokens"],
        "h20":t["h20"],"prefix":t["prefix_n"],"prefill_tokens":t["prompt_n"],
        "queue_ms":t["queue_ms"],"prompt_ms":t["prompt_ms"],"server_first_ms":t["ttft_ms"],
        "cached":r.usage["prompt_tokens_details"]["cached_tokens"],
        "decode":rate(n,seconds("predicted_ms").filter(|_|confirmed)),
        "prefill":rate(&t["prompt_n"],seconds("prompt_ms")),
        "rounds_per_s":rate(&t["rounds"],seconds("predicted_ms")),
        "accepted":t["draft_n_accepted"],"drafts":t["draft_n"],
        "visible_ms":r.visible_ms,"wall_ms":wall*1000.,"end_to_end":rate(n,Some(wall))})
}

#[test]
fn separate_windows() {
    let r = wire::Reply {
        usage: json!({"completion_tokens":494}),
        timings: json!({"predicted_n":494,"predicted_ms":2000,"rounds":220}),
        ..Default::default()
    };
    let m = metrics(&r, 4.3);
    assert_eq!(m["decode"], 247.);
    assert_eq!(m["rounds_per_s"], 110.);
    assert!((m["end_to_end"].as_f64().unwrap() - 114.9).abs() < 0.1);
    assert!(metrics(&Default::default(), 0.)["decode"].is_null());
}
