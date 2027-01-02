//! Owned, loopback-only server. The app surface and all confirmations are synthetic.
use crate::support::{
    api::Harness,
    lines::{Lines, open},
};
use bytes::Bytes;
use devbox_api::{EnvSnapshot, McpConnect, McpSource, McpTransport, TlsOptions};
use http_body_util::{BodyExt, Full};
use serde_json::{Value, json};
use std::{
    convert::Infallible,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Notify;

const WAIT: Duration = Duration::from_secs(8);
const URI: &str = "ui://demo/main";
const MIME: &str = "text/html;profile=mcp-app";

mod review;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Normal,
    Large,
    Secret,
    Malformed,
    Notification,
    RejectedSibling,
    Nested,
    HoldNext,
    RefuseList(Option<i64>),
}

#[derive(Default)]
struct Peer {
    mode: Mutex<Mode>,
    legacy: bool,
    sent: Mutex<Vec<Value>>,
    changed: Mutex<bool>,
    hold: bool,
    checking: Notify,
    resume: Notify,
}
struct Server {
    url: String,
    peer: Arc<Peer>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Peer {
    fn count(&self, method: &str) -> usize {
        self.sent
            .lock()
            .expect("lock the request log to count calls")
            .iter()
            .filter(|v| v["method"] == method)
            .count()
    }
    async fn answer(
        &self,
        req: hyper::Request<hyper::body::Incoming>,
    ) -> hyper::Response<Full<Bytes>> {
        let (head, body) = req.into_parts();
        let body = body
            .collect()
            .await
            .expect("read the complete HTTP request body")
            .to_bytes();
        let mut msg: Value = serde_json::from_slice(&body).expect("parse the MCP request JSON");
        if let Some(item) = head.headers.get("mcp-param-count") {
            msg["mirror"] = json!(
                item.to_str()
                    .expect("read the mcp-param-count header as text")
            );
        }
        self.sent
            .lock()
            .expect("lock the request log for recording")
            .push(msg.clone());
        let mut reply = json!({"jsonrpc":"2.0","id":msg["id"]});
        let mode = *self.mode.lock().expect("read the fixture response mode");
        if let Mode::RefuseList(code) = mode
            && msg["method"] == "tools/list"
        {
            return review::refuse_list(reply, code);
        }
        let mut caps = json!({"tools":{"listChanged":true},"resources":{}});
        if mode == Mode::Nested {
            caps["extra"] = json!({"token":"fixture-secret"});
        }
        let result = match msg["method"]
            .as_str()
            .expect("MCP request must include a method name")
        {
            "server/discover" if self.legacy => {
                reply["error"] = json!({"code":-32601,"message":"legacy"});
                None
            }
            "server/discover" => {
                Some(json!({"capabilities":caps,"supportedVersions":["2026-07-28"]}))
            }
            "initialize" => Some(json!({
                "capabilities":caps,"serverInfo":{"name":"local","version":"1"},"protocolVersion":"2025-11-25"
            })),
            "tools/list" => {
                if self.hold && self.count("tools/list") == 2 {
                    self.checking.notify_one();
                    self.resume.notified().await;
                }
                let description = if *self
                    .changed
                    .lock()
                    .expect("read the tool definition change flag")
                {
                    "different"
                } else {
                    "original"
                };
                let mut data = json!({"tools":[
                    {"name":"show","inputSchema":{"type":"object"},"_meta":{"ui":{"resourceUri":URI}}},
                    {"name":"next","description":description,
                     "inputSchema":{"type":"object","properties":{"count":{"type":"integer","x-mcp-header":"count"}}},
                     "_meta":{"ui":{"visibility":["app"]}}},
                    {"name":"private","inputSchema":{"type":"object"},"_meta":{"ui":{"visibility":["model"]}}}
                ]});
                if mode == Mode::RejectedSibling {
                    data["tools"]
                        .as_array_mut()
                        .expect("fixture catalog must contain a tools array")
                        .push(json!({
                            "name":"broken","inputSchema":{"type":"object","properties":{
                                "n":{"type":"number","x-mcp-header":"invalid"}
                            }}
                        }));
                }
                Some(data)
            }
            "tools/call" => match mode {
                Mode::HoldNext if msg["params"]["name"] == "next" => {
                    *self.mode.lock().expect("hold just one call") = Mode::Normal;
                    self.checking.notify_one();
                    self.resume.notified().await;
                    Some(json!({"content":[]}))
                }
                Mode::Large => Some(
                    json!({"content":[{"type":"text","text":"a".repeat(1_200_000)}],
                        "structuredContent":{"samples":vec![1;16_385]}}),
                ),
                Mode::Secret => {
                    Some(json!({"content":[],"structuredContent":{"token":"fixture-secret"}}))
                }
                Mode::Malformed => Some(json!({"content":[],"isError":"wrong"})),
                Mode::Notification => {
                    let changed =
                        json!({"jsonrpc":"2.0","method":"notifications/tools/list_changed"});
                    return hyper::Response::builder()
                        .header("content-type", "text/event-stream")
                        .body(Full::new(Bytes::from(format!("data: {changed}\n\n"))))
                        .expect("build the catalog invalidation SSE response");
                }
                Mode::Nested => {
                    reply["error"] =
                        json!({"code":-32000,"message":"{\"token\":\"fixture-secret\"}"});
                    None
                }
                _ => Some(json!({"content":[{"type":"text","text":"done"}]})),
            },
            "resources/read" => Some(json!({"contents":[{
                "uri":URI,"mimeType":MIME,"text":"<body>owned</body>"
            }]})),
            _ => {
                return hyper::Response::builder()
                    .status(202)
                    .body(Full::new(Bytes::new()))
                    .expect("build the empty HTTP 202 response");
            }
        };
        if let Some(mut value) = result {
            if !self.legacy {
                value["resultType"] = json!("complete");
                value["ttlMs"] = json!(0);
                value["cacheScope"] = json!("private");
            }
            reply["result"] = value;
        }
        hyper::Response::builder()
            .header("content-type", "application/json")
            .body(Full::new(Bytes::from(reply.to_string())))
            .expect("build the MCP JSON response")
    }
}

impl Server {
    async fn start(legacy: bool, hold: bool) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind the loopback MCP fixture");
        let address = listener
            .local_addr()
            .expect("read the bound fixture address");
        let url = format!("http://{address}/mcp");
        let peer = Arc::new(Peer {
            legacy,
            hold,
            ..Peer::default()
        });
        let owner = peer.clone();
        let task = tokio::spawn(async move {
            let mut clients = tokio::task::JoinSet::new();
            while let Ok((s, _)) = listener.accept().await {
                let peer = owner.clone();
                clients.spawn(async move {
                    let service = hyper::service::service_fn(move |req| {
                        let peer = peer.clone();
                        async move { Ok::<_, Infallible>(peer.answer(req).await) }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(hyper_util::rt::TokioIo::new(s), service)
                        .await;
                });
            }
        });
        Self { url, peer, task }
    }
    async fn connect(&self, h: &Harness, apps: bool) -> Lines {
        let p = McpConnect {
            transport: McpTransport::Http {
                url: self.url.clone(),
                headers: vec![],
                tls: TlsOptions::default(),
            },
            source: McpSource::Draft,
            env: EnvSnapshot::default(),
        };
        let mut io = if apps {
            open(|ctx| h.api.mcp_apps_connect(ctx, p, &h.collections))
                .await
                .expect("open the MCP Apps stream")
        } else {
            open(|ctx| h.api.mcp_connect(ctx, p, &h.collections))
                .await
                .expect("open the ordinary MCP inspector stream")
        };
        let ready = io.next(WAIT).await.expect("receive the MCP ready event");
        assert_eq!(ready["type"], "ready");
        if *self
            .peer
            .mode
            .lock()
            .expect("read the fixture response mode")
            == Mode::Nested
        {
            assert!(!ready.to_string().contains("fixture-secret"));
            assert!(
                ready["capabilitiesJson"]
                    .as_str()
                    .expect("ready event must contain serialized capabilities")
                    .contains(devbox_api::REDACTED)
            );
        }
        io
    }
}
fn action(id: &str, action: Value) -> Value {
    json!({"type":"view","id":id,"action":action})
}
async fn send(io: &mut Lines, req: Value) -> Value {
    io.send(req.clone()).await;
    let event = io
        .next(WAIT)
        .await
        .expect("receive the matching MCP response");
    assert_eq!(event["id"], req["id"]);
    event
}
async fn run(io: &mut Lines) {
    assert_eq!(
        send(io, json!({"type":"list","id":"catalog","what":"tools"})).await["type"],
        "result"
    );
    assert_eq!(
        send(
            io,
            json!({"type":"call","id":"origin","name":"show","argumentsJson":"{\"hello\":1}"})
        )
        .await["type"],
        "result"
    );
}
async fn view(io: &mut Lines) -> Value {
    let opened = send(
        io,
        action("open", json!({"type":"open","resultId":"origin","uri":URI})),
    )
    .await;
    let e = &opened["event"];
    assert_eq!(e["type"], "opened");
    assert_eq!(e["tool"], "show");
    assert_eq!(e["html"], "<body>owned</body>");
    assert_eq!(e["inputJson"], r#"{"hello":1}"#);
    assert!(
        e["resultJson"]
            .as_str()
            .expect("opened view must include the original result JSON")
            .contains("done")
    );
    e["view"].clone()
}
async fn approval(io: &mut Lines, v: &Value, id: &str) -> Value {
    let event = send(
        io,
        action(
            id,
            json!({
                "type":"prepare","view":v,"name":"next","argumentsJson":"{\"count\":4}"
            }),
        ),
    )
    .await;
    assert_eq!(event["event"]["type"], "approval");
    let mut approved = event["event"].clone();
    approved["type"] = json!("approve");
    approved
}

#[tokio::test]
async fn ordinary_stream_does_not_advertise_or_accept_views() {
    let h = Harness::new().await;
    for legacy in [true, false] {
        let s = Server::start(legacy, false).await;
        let mut io = s.connect(&h, false).await;
        run(&mut io).await;
        assert_eq!(
            send(
                &mut io,
                action("open", json!({"type":"open","resultId":"origin","uri":URI}))
            )
            .await["type"],
            "error"
        );
        io.close();
        assert_eq!(s.peer.count("resources/read"), 0);
        assert!(
            !s.peer
                .sent
                .lock()
                .expect("inspect the ordinary MCP handshake")
                .iter()
                .any(|m| m.to_string().contains("io.modelcontextprotocol/ui"))
        );
    }
}

#[tokio::test]
async fn both_generations_require_a_real_result_and_recheck_before_one_exact_call() {
    let h = Harness::new().await;
    for legacy in [true, false] {
        let s = Server::start(legacy, false).await;
        let mut io = s.connect(&h, true).await;
        run(&mut io).await;
        assert_eq!(
            send(
                &mut io,
                action("wrong", json!({"type":"open","resultId":"other","uri":URI}))
            )
            .await["type"],
            "error"
        );
        assert_eq!(s.peer.count("resources/read"), 0);
        let v = view(&mut io).await;
        let listed = send(
            &mut io,
            action("visible", json!({"type":"list","view":v,"what":"tools"})),
        )
        .await;
        let raw = listed["event"]["json"]
            .as_str()
            .expect("the view must receive a serialized tool list");
        let list: Value = serde_json::from_str(raw).expect("parse the app-visible tool list");
        let tools = list["tools"].as_array().expect("app-visible tools array");
        assert_eq!(tools.len(), 2);
        assert!(!list.to_string().contains("private"));
        let approved = approval(&mut io, &v, "review").await;
        assert_eq!(s.peer.count("tools/call"), 1);
        let event = send(&mut io, action("confirm", approved.clone())).await;
        assert_eq!(event["event"]["type"], "result");
        assert_eq!(
            send(&mut io, action("again", approved)).await["type"],
            "error"
        );
        io.close();
        assert_eq!(s.peer.count("tools/call"), 2);
        assert_eq!(s.peer.count("tools/list"), 2);
        let sent = s
            .peer
            .sent
            .lock()
            .expect("inspect negotiated MCP capabilities");
        for m in sent
            .iter()
            .filter(|m| !legacy || m["method"] == "initialize")
        {
            let caps = if legacy {
                &m["params"]["capabilities"]
            } else {
                &m["params"]["_meta"]["io.modelcontextprotocol/clientCapabilities"]
            };
            assert_eq!(
                caps["extensions"]["io.modelcontextprotocol/ui"]["mimeTypes"],
                json!([MIME])
            );
        }
        let call = sent
            .iter()
            .rfind(|m| m["method"] == "tools/call")
            .expect("find the approved follow-up tool call");
        assert_eq!(call["params"]["arguments"], json!({"count":4}));
        if !legacy {
            assert_eq!(call["mirror"], "4");
        }
    }
}

#[tokio::test]
async fn altered_arguments_consume_authorization_and_a_changed_definition_prevents_dispatch() {
    let h = Harness::new().await;
    let s = Server::start(false, false).await;
    let mut io = s.connect(&h, true).await;
    run(&mut io).await;
    let v = view(&mut io).await;
    let original = approval(&mut io, &v, "review").await;
    let mut changed = original.clone();
    changed["argumentsJson"] = json!("{\"count\":5}");
    assert_eq!(
        send(&mut io, action("changed", changed)).await["type"],
        "error"
    );
    assert_eq!(
        send(&mut io, action("reuse", original)).await["type"],
        "error"
    );
    let check = approval(&mut io, &v, "another").await;
    *s.peer
        .changed
        .lock()
        .expect("replace the fixture tool definition") = true;
    io.send(action("race", check)).await;
    let events = [
        io.next(WAIT).await.expect("first invalidation event"),
        io.next(WAIT).await.expect("second invalidation event"),
    ];
    assert!(
        events
            .iter()
            .any(|e| e["id"] == "race" && e["type"] == "error")
    );
    assert!(
        events
            .iter()
            .any(|e| e["id"] == "" && e["event"]["type"] == "closed")
    );
    assert_eq!(s.peer.count("tools/call"), 1);
    io.close();
}

#[tokio::test]
async fn close_during_recheck_cancels_the_review_without_a_late_tool_call() {
    let h = Harness::new().await;
    let s = Server::start(false, true).await;
    let mut io = s.connect(&h, true).await;
    run(&mut io).await;
    let v = view(&mut io).await;
    let approved = approval(&mut io, &v, "prepare").await;
    io.send(action("confirm", approved)).await;
    tokio::time::timeout(WAIT, s.peer.checking.notified())
        .await
        .expect("held list");
    io.send(action("close", json!({"type":"close","view":v})))
        .await;
    let events = [
        io.next(WAIT)
            .await
            .expect("first event after closing during review"),
        io.next(WAIT)
            .await
            .expect("second event after closing during review"),
    ];
    assert!(
        events
            .iter()
            .any(|e| e["id"] == "confirm" && e["type"] == "cancelled")
    );
    assert!(
        events
            .iter()
            .any(|e| e["id"] == "close" && e["event"]["type"] == "closed")
    );
    s.peer.resume.notify_one();
    assert_eq!(
        send(
            &mut io,
            action("stale", json!({"type":"read","view":v,"uri":URI}))
        )
        .await["type"],
        "error"
    );
    assert_eq!(s.peer.count("tools/call"), 1);
    io.close();
}

#[tokio::test]
async fn cancelling_a_pending_confirmation_does_not_cancel_the_original_or_leave_a_reusable_token()
{
    let h = Harness::new().await;
    let s = Server::start(false, true).await;
    let mut io = s.connect(&h, true).await;
    run(&mut io).await;
    let v = view(&mut io).await;
    let approved = approval(&mut io, &v, "prepare").await;
    io.send(action("confirm", approved.clone())).await;
    tokio::time::timeout(WAIT, s.peer.checking.notified())
        .await
        .expect("held list");
    io.send(json!({"type":"cancel","id":"confirm"})).await;
    assert_eq!(
        io.next(WAIT)
            .await
            .expect("receive the confirmation cancellation"),
        json!({"type":"cancelled","id":"confirm"})
    );
    s.peer.resume.notify_one();
    assert_eq!(
        send(&mut io, action("again", approved)).await["type"],
        "error"
    );
    let read = send(
        &mut io,
        action("read", json!({"type":"read","view":v,"uri":URI})),
    )
    .await;
    assert_eq!(read["event"]["type"], "result");
    assert_eq!(s.peer.count("tools/call"), 1);
    io.close();
}

#[tokio::test]
async fn an_explicit_refresh_closes_the_active_view_even_for_an_identical_catalog() {
    let h = Harness::new().await;
    let s = Server::start(true, false).await;
    let mut io = s.connect(&h, true).await;
    run(&mut io).await;
    let v = view(&mut io).await;
    let approved = approval(&mut io, &v, "prepare").await;
    io.send(json!({"type":"list","id":"new-list","what":"tools","cursor":null}))
        .await;
    assert_eq!(
        io.next(WAIT)
            .await
            .expect("close the view on catalog refresh"),
        action_event(&v)
    );
    assert_eq!(
        io.next(WAIT)
            .await
            .expect("receive the refreshed tool list")["id"],
        "new-list"
    );
    assert_eq!(
        send(&mut io, action("again", approved)).await["type"],
        "error"
    );
    assert_eq!(
        send(
            &mut io,
            action("old", json!({"type":"open","resultId":"origin","uri":URI}))
        )
        .await["type"],
        "error"
    );
    assert_eq!(s.peer.count("tools/call"), 1);
    assert_eq!(s.peer.count("resources/read"), 1);
    io.close();
}

fn action_event(view: &Value) -> Value {
    json!({"type":"view","id":"","event":{"type":"closed","view":view}})
}
