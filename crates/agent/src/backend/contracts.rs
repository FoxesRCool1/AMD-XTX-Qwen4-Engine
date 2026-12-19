//! Exercise the binding without loading a model or starting an external service.
use super::*;
use inference::{Cancel, CancelState};
use std::cell::Cell;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

struct Alternate<'a>(&'a Cell<u32>);

impl ModelAdapter for Alternate<'_> {
    type Decoder = Decoder;
    fn id(&self) -> &'static str {
        "fixture-v1"
    }

    fn prepare<'a>(&self, turn: Turn<'a>, plan: Plan<'a>) -> Result<PreparedInput<'a>> {
        self.0.set(self.0.get() + 1);
        Ok(PreparedInput {
            body: std::borrow::Cow::Owned(json!({"input":turn.messages[0]["content"]})),
            stream: plan.stream,
        })
    }

    fn decoder(&self, id: Option<&str>, _: &Value) -> Result<Decoder> {
        assert_eq!(id, Some("second"));
        Ok(Decoder::default())
    }
}

fn answer(text: &str) -> Value {
    json!({"choices":[{"message":{"content":text},"finish_reason":"stop"}],
        "usage":{"completion_tokens":2}})
}

#[tokio::test]
async fn adapter_is_bound_once_per_request_on_the_same_router() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let router = axum::Router::new().fallback(move |bytes: axum::body::Bytes| {
        count.fetch_add(1, Ordering::SeqCst);
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        async move {
            if body == json!({"input":"hello"}) {
                answer("alternate").to_string()
            } else {
                assert_eq!(body["messages"][0]["content"], "hello");
                answer("original").to_string()
            }
        }
    });
    let count = Cell::new(0);
    let mut a = Backend::fixture(router.clone());
    let mut b = Session::new(Transport::Native(router), Alternate(&count));
    let req =
        json!({"metadata":{"request_id":"first"},"messages":[{"role":"user","content":"hello"}]});
    let mut other = req.clone();
    other["metadata"]["request_id"] = json!("second");
    let (a, b) = tokio::join!(a.complete(&req), b.complete(&other));
    assert_eq!(a.unwrap().text, "original");
    assert_eq!(b.unwrap().text, "alternate");
    assert_eq!(count.get(), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn invalid_input_fails_before_dequeue_and_cancel_never_replays() {
    let mut session = Backend::replay([answer("first"), answer("second")].into());
    let invalid = json!({"messages":[{"content":"no role"}]});
    let err = session.complete(&invalid).await.err().unwrap();
    assert_eq!(Failure::classify(&err), Some(Failure::InvalidTemplate));
    let req = json!({"metadata":{"request_id":"one"}});
    let first = session.start(&req).await.unwrap();
    let mut second = session.start(&req).await.unwrap();
    assert_eq!(first.cancel(), CancelState::Stopped);
    assert_eq!(second.next().await.unwrap(), Some(""));
    assert_eq!(second.next().await.unwrap(), None);
    let reply = second.finish(false, false).unwrap();
    assert_eq!(reply.text, "second");
    assert_eq!(reply.finish, "stop");
    assert_eq!(reply.usage["completion_tokens"], 2);
    assert!(session.complete(&req).await.is_err());
}

#[tokio::test]
async fn body_is_only_polled_on_demand_and_cancel_releases_it() {
    let polls = Arc::new(AtomicUsize::new(0));
    let count = polls.clone();
    let router = axum::Router::new().fallback(move || {
        let count = count.clone();
        async move {
            axum::body::Body::from_stream(futures_util::stream::poll_fn(move |_| {
                count.fetch_add(1, Ordering::SeqCst);
                std::task::Poll::Ready(Some(Ok::<_, std::convert::Infallible>(
                    "data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\n",
                )))
            }))
        }
    });
    let mut session = Backend::fixture(router);
    let req = json!({"stream":true});
    let mut handle = session.start(&req).await.unwrap();
    assert_eq!(polls.load(Ordering::SeqCst), 0);
    assert_eq!(handle.next().await.unwrap(), Some("a"));
    tokio::task::yield_now().await;
    assert_eq!(polls.load(Ordering::SeqCst), 1);
    assert_eq!(handle.cancel(), CancelState::Requested);
    drop(session);
    assert_eq!(Arc::strong_count(&polls), 1);
}

#[tokio::test]
async fn no_lifecycle_on_shared_or_simulated_workers() {
    for backend in [Backend::http(0), Backend::replay([].into())] {
        let err = backend.set_power(Power::Sleep).await.unwrap_err();
        assert_eq!(Failure::classify(&err), Some(Failure::MissingCapability));
    }
}

#[tokio::test]
async fn distinct_failures_and_no_retry() {
    for (code, kind, expected) in [
        (400, "exceed_context_size_error", Failure::ContextTooLong),
        (500, "out_of_memory", Failure::OutOfMemory),
        (504, "timeout", Failure::Timeout),
        (503, "unavailable_error", Failure::Transport),
        (200, "malformed", Failure::InvalidOutput),
    ] {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let router = axum::Router::new().fallback(move || {
            count.fetch_add(1, Ordering::SeqCst);
            async move {
                let body = if code == 200 {
                    json!({})
                } else {
                    json!({"error":{"type":kind}})
                };
                (
                    axum::http::StatusCode::from_u16(code).unwrap(),
                    body.to_string(),
                )
            }
        });
        let err = Backend::fixture(router)
            .complete(&json!({}))
            .await
            .err()
            .unwrap();
        assert_eq!(Failure::classify(&err), Some(expected));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn native_admission_errors_are_distinct_from_unavailable_and_disk_full() {
    for (status, msg, expected) in [
        (
            503,
            "cannot load: heap Device: need 5.000 GiB, only 1.000 GiB free in the budget",
            Failure::OutOfMemory,
        ),
        (503, "request queue full", Failure::Overloaded),
        (503, "upload cancelled", Failure::Cancelled),
        (503, "the engine thread is gone", Failure::Transport),
        (507, "insufficient storage", Failure::Transport),
    ] {
        let body = json!({"error":{"message":msg}});
        assert_eq!(
            Failure::response(status, "/v1/chat/completions", &body),
            expected
        );
        let err = expected.diagnostic(msg);
        assert_eq!(format!("{err:#}"), msg);
        assert_eq!(Failure::classify(&err), Some(expected));
    }
}

#[tokio::test]
async fn separated() {
    let rig = |s| {
        Backend::replay([json!({"choices":[{"message":{"content":s},"finish_reason":"stop"}],"usage":{"completion_tokens":1}})].into())
    };
    let (mut a, mut b) = (rig("a"), rig("b"));
    let (a, b) = tokio::join!(a.complete(&Value::Null), b.complete(&Value::Null));
    assert_eq!((a.unwrap().text, b.unwrap().text), ("a".into(), "b".into()));
    for code in [400, 429, 503] {
        let router = axum::Router::new()
            .fallback(move || async move { axum::http::StatusCode::from_u16(code).unwrap() });
        assert!(
            Backend::fixture(router)
                .complete(&Value::Null)
                .await
                .is_err()
        );
    }
}
