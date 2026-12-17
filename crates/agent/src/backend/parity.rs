//! Exercise the real HTTP connection and in-process bodies with identical
//! scripted events. No worker or model needed.
use super::*;
use axum::{
    Json, Router,
    body::{Body, Bytes},
    routing::post,
};
use hyper::body::{Body as HttpBody, Frame};
use std::pin::Pin;
use std::task::{Context as TaskContext, Poll};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

struct Waiting(UnboundedSender<&'static str>, bool);
impl Drop for Waiting {
    fn drop(&mut self) {
        let _ = self.0.send("dropped");
    }
}
impl HttpBody for Waiting {
    type Data = Bytes;
    type Error = std::convert::Infallible;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut TaskContext<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        if self.1 {
            return Poll::Pending;
        }
        self.1 = true;
        self.0.send("started").unwrap();
        Poll::Ready(Some(Ok(Frame::data(Bytes::from_static(
            b"data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n",
        )))))
    }
}

#[tokio::test]
async fn transports_preserve_tool_groups_and_cancel_a_stalled_stream() {
    let (tx, mut rx) = unbounded_channel();
    let models = axum::routing::get(|| async {
        let meta = json!({"chat_protocol":"amd-engine-chat-v1","engine":{"seq_ctx":32768}});
        Json(json!({"data":[{"meta":meta}]}))
    });
    let router = Router::new().route("/v1/models", models).route(
        "/v1/chat/completions",
        post(move |Json(req): Json<Value>| {
            let tx = tx.clone();
            async move {
                if req["stream"] == true {
                    return Body::new(Waiting(tx, false));
                }
                assert_eq!(req["messages"][0]["role"], "assistant");
                assert_eq!(req["messages"][1]["role"], "tool");
                assert_eq!(req["messages"][1]["tool_call_id"], "previous");
                Body::from(
                    json!({"choices":[{"message":{"tool_calls":[{
                "id":"next","function":{"name":"list_files","arguments":"{}"}
            }]},"finish_reason":"tool_calls"}],"usage":{"completion_tokens":9}})
                    .to_string(),
                )
            }
        }),
    );
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    let http = router.clone();
    let server = tokio::spawn(async move { axum::serve(socket, http).await.unwrap() });
    for mut backend in [Backend::native(router), Backend::http(port)] {
        backend.config().await.unwrap();
        let mut req = json!({"stream":false,"tools":[{"type":"function","function":{"name":"list_files","parameters":{"type":"object"}}}],"messages":[
            {"role":"assistant","tool_calls":[{"id":"previous","function":{"name":"git_diff","arguments":"{}"}}]},
            {"role":"tool","tool_call_id":"previous","content":"empty"}
        ]});
        let reply = backend.complete(&req).await.unwrap();
        assert_eq!(reply.calls[&0].id, "next");
        assert_eq!(reply.calls[&0].name, "list_files");
        req["stream"] = json!(true);
        let task = tokio::spawn(async move { backend.complete(&req).await });
        let deadline = Duration::from_secs(2);
        assert_eq!(
            tokio::time::timeout(deadline, rx.recv()).await.unwrap(),
            Some("started")
        );
        task.abort();
        assert!(task.await.is_err());
        assert_eq!(
            tokio::time::timeout(deadline, rx.recv()).await.unwrap(),
            Some("dropped")
        );
    }
    server.abort();
}
