use super::*;
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{Request, Response, body::Incoming, server::conn::http1, service::service_fn};
use hyper_util::rt::TokioIo;
use std::{
    collections::VecDeque,
    convert::Infallible,
    sync::{Arc, Mutex},
};

struct RequestLog {
    method: Method,
    target: String,
    version: Option<String>,
    content_type: Option<String>,
    body: Value,
}

type Log = Arc<Mutex<Vec<RequestLog>>>;

struct Remote {
    t: Transport,
    log: Log,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl Remote {
    async fn new(binding: &'static str, read_only: bool, replies: Vec<(u16, Value)>) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("fixture");
        let origin = format!("http://{}", listener.local_addr().expect("fixture"));
        let endpoint = format!("{origin}/agents/project");
        let card = if read_only {
            ez_card(&endpoint)
        } else {
            card(&endpoint, binding)
        };
        let t = Transport::fixture(&endpoint, Some(&format!("{origin}/card")));
        let record: Log = Arc::default();
        let log = record.clone();
        let queue = Arc::new(Mutex::new(VecDeque::from(replies)));
        let handle = tokio::spawn(async move {
            let mut sockets = tokio::task::JoinSet::new();
            while let Ok((socket, _)) = listener.accept().await {
                let (queue, card, log) = (queue.clone(), card.clone(), record.clone());
                sockets.spawn(async move {
                    let service = service_fn(move |req: Request<Incoming>| {
                        let (queue, card, log) = (queue.clone(), card.clone(), log.clone());
                        async move {
                            let (parts, stream) = req.into_parts();
                            let bytes = stream.collect().await.expect("owned body").to_bytes();
                            let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                            let headers = |name: &str| {
                                parts
                                    .headers
                                    .get(name)
                                    .and_then(|v| v.to_str().ok())
                                    .map(str::to_owned)
                            };
                            let discovery = parts.uri.path() == "/card";
                            log.lock().expect("log").push(RequestLog {
                                method: parts.method,
                                target: parts.uri.to_string(),
                                version: headers("a2a-version"),
                                content_type: headers("content-type"),
                                body: body.clone(),
                            });
                            let (status, result) = if discovery {
                                (200, card)
                            } else {
                                queue
                                    .lock()
                                    .expect("queue")
                                    .pop_front()
                                    .unwrap_or((500, Value::Null))
                            };
                            let (kind, payload) = if !discovery && binding == "JSONRPC" {
                                (
                                    JSON,
                                    json!({"jsonrpc":"2.0","id":body["id"],"result":result}),
                                )
                            } else if discovery {
                                (JSON, result)
                            } else {
                                (A2A_JSON, result)
                            };
                            let response = Response::builder()
                                .status(status)
                                .header(header::CONTENT_TYPE, kind)
                                .body(Full::new(Bytes::from(payload.to_string())))
                                .expect("response");
                            Ok::<_, Infallible>(response)
                        }
                    });
                    let _ = http1::Builder::new()
                        .serve_connection(TokioIo::new(socket), service)
                        .await;
                });
            }
        });
        Self { t, log, handle }
    }
}

fn page() -> Value {
    json!({"tasks":[task("TASK_STATE_WORKING")],"pageSize":50,"totalSize":2,"nextPageToken":"cursor2"})
}

#[tokio::test]
async fn ez_code_reads_its_sessions_but_never_tries_a_write() {
    let remote = Remote::new(
        "JSONRPC",
        true,
        vec![(200, page()), (200, task("TASK_STATE_COMPLETED"))],
    )
    .await;
    let t = &remote.t;
    let info = probe(t).await.expect("probe");
    let page = list(t, &info, None).await.expect("page");
    assert_eq!(page.tasks[0].state, ExternalState::Working);
    assert_eq!(page.tasks[0].label, "Example");
    assert_eq!(page.next.as_deref(), Some("cursor2"));
    assert_eq!(
        get(t, &info, "t1").await.expect("status").state,
        ExternalState::Completed
    );
    assert_eq!(
        send(t, &info, &input(), None, "m1").await.err(),
        Some(ExternalFault::ReadOnly)
    );
    assert_eq!(
        cancel(t, &info, "t1").await.err(),
        Some(ExternalFault::ReadOnly)
    );
    let requests = remote.log.lock().expect("log");
    assert_eq!(requests.len(), 3);
    assert!(requests.iter().all(|r| r.version.as_deref() == Some("1.0")));
    assert_eq!(requests[1].target, "/agents/project");
    assert_eq!(requests[1].body["method"], "ListTasks");
    assert_eq!(requests[2].body["method"], "GetTask");
    assert_eq!(requests[2].body["params"], json!({"id":"t1"}));
    assert_ne!(requests[1].body["id"], requests[2].body["id"]);
}

#[tokio::test]
async fn http_json_paths_and_continuation_are_derived_from_the_same_owned_interface() {
    let remote = Remote::new(
        "HTTP+JSON",
        false,
        vec![
            (200, page()),
            (200, task("TASK_STATE_INPUT_REQUIRED")),
            (200, json!({"task":task("TASK_STATE_WORKING")})),
            (200, task("TASK_STATE_CANCELED")),
        ],
    )
    .await;
    let t = &remote.t;
    let info = probe(t).await.expect("probe");
    list(t, &info, Some("opaque+1/=")).await.expect("list");
    assert!(get(t, &info, "../other").await.is_err());
    let prior = get(t, &info, "t1").await.expect("get");
    let sent = send(t, &info, &input(), Some(&prior), "m1")
        .await
        .expect("send");
    assert_eq!(sent.state, ExternalState::Working);
    assert_eq!(
        cancel(t, &info, "t1").await.expect("cancel").state,
        ExternalState::Canceled
    );
    let requests = remote.log.lock().expect("log");
    assert_eq!(requests.len(), 5);
    assert!(requests.iter().all(|r| r.version.as_deref() == Some("1.0")));
    assert_eq!(requests[1].method, Method::GET);
    assert_eq!(
        requests[1].target,
        "/agents/project/tasks?pageSize=50&historyLength=0&pageToken=opaque%2B1%2F%3D"
    );
    assert_eq!(requests[2].target, "/agents/project/tasks/t1");
    assert_eq!(requests[3].method, Method::POST);
    assert_eq!(requests[3].target, "/agents/project/message:send");
    assert_eq!(requests[3].content_type.as_deref(), Some(A2A_JSON));
    assert_eq!(requests[3].body["message"]["messageId"], "m1");
    assert_eq!(requests[3].body["message"]["contextId"], "c1");
    assert_eq!(requests[4].target, "/agents/project/tasks/t1:cancel");
}

#[tokio::test]
async fn direct_answers_refusals_and_unknown_outcomes_never_trigger_a_replay() {
    let remote = Remote::new(
        "JSONRPC",
        false,
        vec![
            (200, json!({"message":assistant("answer")})),
            (403, json!({})),
            (503, json!({})),
            (200, json!({"task":task("TASK_STATE_CANCELED")})),
        ],
    )
    .await;
    let t = &remote.t;
    let info = probe(t).await.expect("probe");
    let sent = send(t, &info, &input(), None, "m1")
        .await
        .expect("response");
    assert_eq!(sent.remote_id, None);
    assert_eq!(sent.state, ExternalState::Completed);
    assert_eq!(sent.events[0].text, "answer");
    assert_eq!(
        send(t, &info, &input(), None, "m2").await.err(),
        Some(ExternalFault::Auth)
    );
    assert_eq!(
        send(t, &info, &input(), None, "m3").await.err(),
        Some(ExternalFault::Disconnected)
    );
    assert_eq!(
        cancel(t, &info, "t1").await.err(),
        Some(ExternalFault::Protocol)
    );
    let requests = remote.log.lock().expect("log");
    assert_eq!(requests.len(), 5);
    assert_eq!(requests[1].body["method"], "SendMessage");
    assert_eq!(requests[4].body["method"], "CancelTask");
}
