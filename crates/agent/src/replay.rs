//! CPU-only input to the real wire decoder. Replay never falls back to a worker.
use super::*;
use std::collections::VecDeque;
use wire::Reply;

#[derive(Deserialize)]
#[serde(untagged)]
enum Script {
    Legacy(VecDeque<Value>),
    Stream(Recording),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recording {
    schema: u8,
    capacity: u64,
    replies: VecDeque<Exchange>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exchange {
    expect_user: Option<String>,
    frames: Vec<Frame>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    at_ms: u64,
    data: Value,
}

#[derive(Clone, Deserialize)]
#[serde(try_from = "Script")]
pub struct ReplayBackend {
    capacity: u64,
    replies: VecDeque<Entry>,
}

#[derive(Clone)]
enum Entry {
    Whole(Value),
    Stream {
        expect_user: Option<String>,
        frames: Vec<(u64, Value)>,
    },
}

impl From<VecDeque<Value>> for ReplayBackend {
    fn from(replies: VecDeque<Value>) -> Self {
        Self {
            capacity: 131072,
            replies: replies.into_iter().map(Entry::Whole).collect(),
        }
    }
}
#[cfg(test)]
impl<const N: usize> From<[Value; N]> for ReplayBackend {
    fn from(rows: [Value; N]) -> Self {
        Self::from(VecDeque::from(rows))
    }
}

impl TryFrom<Script> for ReplayBackend {
    type Error = anyhow::Error;
    fn try_from(script: Script) -> Result<Self> {
        let recording = match script {
            Script::Legacy(rows) => return Ok(Self::from(rows)),
            Script::Stream(recording) => recording,
        };
        ensure!(recording.schema == 1, "unsupported replay version");
        ensure!(
            (1..=262144).contains(&recording.capacity),
            "invalid replay capacity"
        );
        let mut replies = VecDeque::new();
        for row in recording.replies {
            let mut last = 0;
            let mut frames = Vec::new();
            for frame in row.frames {
                ensure!(frame.at_ms >= last, "replay time regressed");
                last = frame.at_ms;
                ensure!(
                    frame.data.is_object() || frame.data == "[DONE]",
                    "invalid replay frame"
                );
                frames.push((last, frame.data));
            }
            replies.push_back(Entry::Stream {
                expect_user: row.expect_user,
                frames,
            });
        }
        Ok(Self {
            capacity: recording.capacity,
            replies,
        })
    }
}
impl ReplayBackend {
    pub fn config(&self) -> Value {
        json!({"seq_ctx":self.capacity,"seqs":1,"estimated":true})
    }

    pub(crate) fn start(&mut self, req: &Value) -> Result<Frames> {
        match self.replies.pop_front().context("replay exhausted")? {
            Entry::Whole(v) => Ok(Frames::Whole(Some(v))),
            Entry::Stream {
                expect_user,
                frames,
            } => {
                if let Some(expected) = expect_user {
                    let actual = req["messages"]
                        .as_array()
                        .and_then(|msgs| msgs.iter().rev().find(|m| m["role"] == "user"));
                    ensure!(
                        actual.is_some_and(|m| m["content"] == expected),
                        "unexpected replay input"
                    );
                }
                Ok(Frames::Stream(frames.into_iter()))
            }
        }
    }
}

pub(crate) enum Frames {
    Whole(Option<Value>),
    Stream(std::vec::IntoIter<(u64, Value)>),
}
impl Frames {
    pub fn streaming(&self) -> bool {
        matches!(self, Self::Stream(_))
    }

    pub async fn next(&mut self) -> Option<(u64, axum::body::Bytes)> {
        match self {
            Self::Whole(v) => Some((0, v.take()?.to_string().into())),
            Self::Stream(frames) => {
                let (ms, v) = frames.next()?;
                tokio::task::yield_now().await;
                let data = if v == "[DONE]" {
                    "data: [DONE]\n\n".into()
                } else {
                    format!("data: {v}\n\n")
                };
                Some((ms, data.into()))
            }
        }
    }
}

pub fn metrics(reply: &Reply) -> Value {
    let seconds = reply.timings["total_ms"]
        .as_f64()
        .filter(|n| *n > 0.)
        .map(|ms| ms / 1000.);
    let mut m = events::metrics(reply, seconds.unwrap_or_default());
    if seconds.is_none() {
        m["wall_ms"] = Value::Null;
    }
    m["source"] = json!("replay");
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    fn recording() -> Value {
        json!({"schema":1,"capacity":32768,"replies":[{"expect_user":"hello","frames":[
            {"at_ms":10,"data":{"choices":[{"delta":{"reasoning_content":"private"}}]}},
            {"at_ms":25,"data":{"choices":[{"delta":{"content":"yes"},"finish_reason":"stop"}],"usage":{"completion_tokens":1}}},
            {"at_ms":50,"data":"[DONE]"}
        ]}]})
    }
    #[tokio::test]
    async fn virtual_clock_and_public_deltas() {
        let req = json!({"messages":[{"role":"user","content":"hello"}]});
        for _ in 0..2 {
            let mut script = Backend::replay(serde_json::from_value(recording()).unwrap());
            assert_eq!(script.config().await.unwrap()["seq_ctx"], 32768);
            let (feed, mut rx) = events::Feed::new(1);
            let reply = events::FEED
                .scope(feed, script.complete(&req))
                .await
                .unwrap();
            let usage = metrics(&reply);
            assert_eq!(usage["visible_ms"], 25);
            assert_eq!(usage["wall_ms"], 50.);
            assert_eq!(usage["end_to_end"], 20.);
            assert!(usage["decode"].is_null());
            assert_eq!(rx.try_recv().unwrap()["data"], "yes");
            assert!(rx.try_recv().is_err());
            assert!(script.complete(&req).await.is_err());
        }
    }
    #[tokio::test]
    async fn malformed_recordings_never_report_success() {
        let mut input = recording();
        input["replies"][0]["frames"][2]["at_ms"] = json!(3);
        assert!(serde_json::from_value::<ReplayBackend>(input).is_err());
        let mut input = recording();
        input["replies"][0]["frames"].as_array_mut().unwrap().pop();
        let mut script = Backend::replay(serde_json::from_value(input).unwrap());
        let req = json!({"messages":[{"role":"user","content":"hello"}]});
        let err = script.complete(&req).await.err().unwrap();
        assert!(err.to_string().contains("truncated stream"));
    }
}
