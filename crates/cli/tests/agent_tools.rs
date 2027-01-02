use devbox_harness::{
    ask_wire::{ASK_PROTOCOL, FromServer, InputKind, ToServer},
    wire::{read_frame, write_frame},
};
use serde_json::{Value, json};
#[path = "mcp_cases/delegated.rs"]
mod modern;
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines},
    net::{UnixListener, UnixStream},
    process::{Child, ChildStdout, Command},
    time::timeout,
};

const WAIT: Duration = Duration::from_secs(15);

struct Server {
    child: Child,
    input: Option<Box<dyn tokio::io::AsyncWrite + Unpin>>,
    output: Lines<BufReader<ChildStdout>>,
}

impl Server {
    fn start(socket: &Path, home: Option<&Path>) -> Self {
        Self::with_input(socket, home, Stdio::piped())
    }

    fn with_input(socket: &Path, home: Option<&Path>, stdin: Stdio) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_devbox"));
        command.env_clear();
        if let Some(home) = home {
            command.env("HOME", home);
        }
        let mut child = command
            .arg("agent-tools")
            .arg(socket)
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .expect("start server");
        let output = BufReader::new(child.stdout.take().expect("stdout")).lines();
        let input = child.stdin.take().map(|pipe| Box::new(pipe) as _);
        Self {
            child,
            input,
            output,
        }
    }

    async fn send(&mut self, request: Value) {
        let bytes = format!("{request}\n");
        self.input
            .as_mut()
            .expect("stdin")
            .write_all(bytes.as_bytes())
            .await
            .expect("send");
    }

    async fn read(&mut self) -> Value {
        let line = timeout(WAIT, self.output.next_line())
            .await
            .expect("reply deadline")
            .expect("read")
            .expect("server stayed up");
        let reply: Value = serde_json::from_str(&line).expect("JSON only");
        assert_eq!(reply["jsonrpc"], "2.0");
        reply
    }

    async fn list(&mut self, accepted: bool) -> Vec<Value> {
        self.send(json!({"jsonrpc":"2.0","method":"initialize","id":1,"params":{
            "protocolVersion":"2025-06-18","clientInfo":{"name":"test","version":"1"},"capabilities":{}
        }})).await;
        let init = self.read().await;
        assert_eq!(init["id"], 1);
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        if accepted {
            assert_eq!(
                init["result"]["instructions"],
                "Hand separate tasks to other coding agents the user allowed for this conversation. Start with list_targets."
            );
        } else {
            assert!(init["result"].get("instructions").is_none());
        }
        self.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
            .await;
        self.send(json!({"jsonrpc":"2.0","method":"tools/list","id":2}))
            .await;
        let reply = self.read().await;
        assert_eq!(reply["id"], 2);
        self.send(json!({"jsonrpc":"2.0","method":"server/discover","id":3}))
            .await;
        assert_eq!(self.read().await["error"]["code"], -32602);
        reply["result"]["tools"].as_array().expect("tools").clone()
    }

    async fn finish(mut self) {
        self.input.take();
        self.exited().await;
    }

    async fn exited(mut self) {
        let status = timeout(WAIT, self.child.wait())
            .await
            .expect("exit deadline")
            .expect("wait");
        assert!(status.success());
        assert!(self.output.next_line().await.expect("EOF").is_none());
        let mut stderr = Vec::new();
        self.child
            .stderr
            .take()
            .expect("stderr")
            .read_to_end(&mut stderr)
            .await
            .expect("read stderr");
        assert!(stderr.is_empty());
    }
}

#[tokio::test]
async fn the_five_and_nothing_else() {
    let dir = tempfile::tempdir().expect("fixture");
    let path = dir.path().join("ask");
    let mut server = Server::start(&path, None);
    assert!(server.list(false).await.is_empty());
    server.finish().await;

    let listener = UnixListener::bind(&path).expect("listen");
    let mut server = Server::start(&path, None);
    let mut host = hello(&listener, InputKind::Pipe).await;
    write_frame(&mut host, &ToServer::Welcome, &[])
        .await
        .expect("welcome");
    let tools = server.list(true).await;
    let expected: [(&str, &[&str]); 5] = [
        ("list_targets", &[]),
        ("start_child", &["target", "instruction"]),
        ("child_status", &["child"]),
        ("send_child", &["child", "instruction"]),
        ("stop_child", &["child"]),
    ];
    assert_eq!(tools.len(), expected.len());
    for (tool, (name, fields)) in tools.iter().zip(expected) {
        assert_eq!(tool["name"], name);
        let schema = &tool["inputSchema"];
        assert_eq!(schema["type"], "object");
        assert_eq!(schema["additionalProperties"], false);
        assert_eq!(schema["required"], json!(fields));
        let properties = schema["properties"].as_object().expect("properties");
        assert_eq!(properties.len(), fields.len());
        for field in fields {
            assert_eq!(properties[*field], json!({"type":"string"}));
        }
    }
    drop(host);
    server.exited().await;

    for closed in [true, false] {
        let started = std::time::Instant::now();
        let mut server = Server::start(&path, None);
        let mut host = hello(&listener, InputKind::Pipe).await;
        if closed {
            write_frame(&mut host, &ToServer::Closed, &[])
                .await
                .expect("closed");
        }
        assert!(server.list(false).await.is_empty());
        if !closed {
            assert!(started.elapsed() >= Duration::from_secs(5));
        }
        assert!(receive(&mut host).await.is_none());
        server.finish().await;
    }
}

async fn receive(host: &mut UnixStream) -> Option<(FromServer, Vec<u8>)> {
    timeout(WAIT, read_frame(host))
        .await
        .expect("frame deadline")
        .expect("frame")
}

async fn hello(listener: &UnixListener, input: InputKind) -> UnixStream {
    let (mut host, _) = timeout(WAIT, listener.accept())
        .await
        .expect("accept deadline")
        .expect("accept");
    assert_eq!(
        receive(&mut host).await,
        Some((
            FromServer::Hello {
                protocol: ASK_PROTOCOL,
                input
            },
            vec![]
        ))
    );
    host
}

async fn accepted() -> (Server, UnixStream) {
    let dir = tempfile::tempdir().expect("fixture");
    let path = dir.path().join("ask");
    let listener = UnixListener::bind(&path).expect("listen");
    let server = Server::start(&path, None);
    let mut host = hello(&listener, InputKind::Pipe).await;
    write_frame(&mut host, &ToServer::Welcome, &[])
        .await
        .expect("welcome");
    (server, host)
}

async fn ask(server: &mut Server, id: Value, name: &str, arguments: Value) {
    server.send(json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}})).await;
}

async fn call(host: &mut UnixStream, expected: &str) -> (u64, Vec<u8>) {
    let (FromServer::Call { id, name }, body) = receive(host).await.expect("frame") else {
        panic!("expected a call");
    };
    assert_eq!(name, expected);
    (id, body)
}

#[tokio::test]
async fn answers_come_as_they_are_ready() {
    let (mut server, mut host) = accepted().await;
    let ids = [json!(1), json!("1"), json!(u64::MAX)];
    let mut calls = Vec::new();
    for (n, id) in ids.iter().enumerate() {
        let args = json!({"child":format!("child-{}",n+1)});
        ask(&mut server, id.clone(), "child_status", args.clone()).await;
        let (number, body) = call(&mut host, "child_status").await;
        assert_eq!(body, args.to_string().as_bytes());
        calls.push(number);
    }
    for n in [2, 0, 1] {
        let id = calls[n];
        let text = format!("reply {n}\n두 번째 줄");
        write_frame(
            &mut host,
            &ToServer::Answer { id, error: n == 1 },
            text.as_bytes(),
        )
        .await
        .expect("answer");
        let reply = server.read().await;
        assert_eq!(reply["id"], ids[n]);
        assert_eq!(
            reply["result"]["content"],
            json!([{"type":"text","text":text}])
        );
        assert_eq!(reply["result"]["isError"] == true, n == 1);
        assert_eq!(
            receive(&mut host).await,
            Some((FromServer::Told { id }, vec![]))
        );
    }
    server.finish().await;
    assert!(receive(&mut host).await.is_none());
}

#[tokio::test]
async fn a_cancelled_call_is_told() {
    let (mut server, mut host) = accepted().await;
    ask(&mut server, json!("same"), "list_targets", json!({})).await;
    let (id, _) = call(&mut host, "list_targets").await;
    server.send(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"same","reason":"stop"}})).await;
    assert_eq!(
        receive(&mut host).await,
        Some((FromServer::Cancel { id }, vec![]))
    );
    ask(&mut server, json!("same"), "list_targets", json!({})).await;
    let (next, _) = call(&mut host, "list_targets").await;
    assert_ne!(id, next);
    for (id, text) in [(id, "late"), (next, "now")] {
        write_frame(
            &mut host,
            &ToServer::Answer { id, error: false },
            text.as_bytes(),
        )
        .await
        .expect("answer");
    }
    let reply = server.read().await;
    assert_eq!(reply["id"], "same");
    assert_eq!(reply["result"]["content"][0]["text"], "now");
    assert_eq!(
        receive(&mut host).await,
        Some((FromServer::Told { id: next }, vec![]))
    );
    server.finish().await;
}

#[tokio::test]
async fn a_long_argument_never_leaves() {
    let (mut server, mut host) = accepted().await;
    for (name, args) in [
        (
            "start_child",
            json!({"target":"t1","instruction":"x".repeat(129*1024)}),
        ),
        ("devbox_projects", json!({})),
    ] {
        ask(&mut server, json!(7), name, args).await;
        let reply = server.read().await;
        assert_eq!(reply["id"], 7);
        assert_eq!(reply["result"]["isError"], true);
    }
    server
        .send(json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"list_targets"}}))
        .await;
    server.finish().await;
    assert!(receive(&mut host).await.is_none());
}

#[tokio::test]
async fn it_reads_no_settings() {
    let dir = tempfile::tempdir().expect("fixture");
    let path = dir.path().join("ask");
    let listener = UnixListener::bind(&path).expect("listen");
    let home = tempfile::tempdir().expect("empty home");
    for setting in [None, Some(home.path())] {
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().expect("socket pair");
        ours.set_nonblocking(true).expect("async");
        let mut server = Server::with_input(
            &path,
            setting,
            Stdio::from(std::os::fd::OwnedFd::from(theirs)),
        );
        server.input = Some(Box::new(UnixStream::from_std(ours).expect("stdin socket")));
        let mut host = hello(
            &listener,
            InputKind::Socket {
                peer: std::process::id(),
            },
        )
        .await;
        write_frame(&mut host, &ToServer::Welcome, &[])
            .await
            .expect("welcome");
        assert_eq!(server.list(true).await.len(), 5);
        server.finish().await;
        assert_eq!(std::fs::read_dir(home.path()).expect("home").count(), 0);
    }
}

#[tokio::test]
async fn an_oversized_line_ends_the_server() {
    let (mut server, mut host) = accepted().await;
    let mut line = br#"{"jsonrpc":"2.0","id":4,"method":"tools/list"}"#.to_vec();
    line.resize(8 * 1024 * 1024, b' ');
    line.push(b'\n');
    let input = server.input.as_mut().expect("input");
    input.write_all(&line).await.expect("full line");
    assert_eq!(server.read().await["id"], 4);
    *line.last_mut().expect("newline") = b' ';
    server
        .input
        .as_mut()
        .expect("input")
        .write_all(&line)
        .await
        .expect("oversized");
    server.exited().await;
    assert!(receive(&mut host).await.is_none());
}

#[tokio::test]
async fn a_ninth_call_is_refused_locally() {
    let (mut server, mut host) = accepted().await;
    for id in 1..=8 {
        ask(&mut server, json!(id), "list_targets", json!({})).await;
        call(&mut host, "list_targets").await;
    }
    ask(&mut server, json!(9), "list_targets", json!({})).await;
    let reply = server.read().await;
    assert_eq!(reply["id"], 9);
    assert_eq!(reply["result"]["isError"], true);
    assert_eq!(
        reply["result"]["content"][0]["text"],
        "Too many calls are waiting. Wait for one of them."
    );
    server.finish().await;
    assert!(receive(&mut host).await.is_none());
}

#[tokio::test]
async fn only_the_original_request_gets_an_answer() {
    let (mut server, mut host) = accepted().await;
    let args = json!({"target":"t1","instruction":"hi"});
    ask(&mut server, json!("pending"), "start_child", args.clone()).await;
    let (id, _) = call(&mut host, "start_child").await;
    for n in 1..=devbox_harness::ask_wire::MAX_ASKS {
        if n > 1 {
            ask(&mut server, json!(n), "list_targets", json!({})).await;
            call(&mut host, "list_targets").await;
        }
        ask(&mut server, json!("pending"), "start_child", args.clone()).await;
        server
            .send(json!({"jsonrpc":"2.0","id":"pending","method":"tools/list"}))
            .await;
    }
    // The marker confirms that even the duplicates at capacity have been read.
    server
        .send(json!({"jsonrpc":"2.0","id":"marker","method":"tools/list"}))
        .await;
    assert_eq!(server.read().await["id"], "marker");
    write_frame(&mut host, &ToServer::Answer { id, error: false }, b"ok")
        .await
        .expect("answer");
    let reply = server.read().await;
    assert_eq!(reply["id"], "pending");
    assert_eq!(reply["result"]["content"][0]["text"], "ok");
    assert_eq!(
        receive(&mut host).await,
        Some((FromServer::Told { id }, vec![]))
    );
    server.finish().await;
    assert!(receive(&mut host).await.is_none());
}

async fn exits_promptly(mut server: Server) {
    let status = timeout(Duration::from_secs(4), server.child.wait()).await;
    if status.is_err() {
        server.child.kill().await.expect("reap");
    }
    assert!(status.expect("blocked write").expect("wait").success());
}

#[tokio::test]
async fn an_undrained_reply_does_not_keep_the_server_alive() {
    for eof in [true, false] {
        let (mut server, mut host) = accepted().await;
        ask(
            &mut server,
            json!(1),
            "child_status",
            json!({"child":"child-1"}),
        )
        .await;
        let (id, _) = call(&mut host, "child_status").await;
        // A legal result whose JSON escapes fill even a 64 KiB pipe.
        write_frame(
            &mut host,
            &ToServer::Answer { id, error: false },
            &vec![1; 32 * 1024],
        )
        .await
        .expect("answer");
        let mut byte = [0];
        timeout(
            WAIT,
            server.output.get_mut().get_mut().read_exact(&mut byte),
        )
        .await
        .expect("first byte")
        .expect("read");
        assert_eq!(byte, [b'{']);
        if eof {
            server.input.take();
            exits_promptly(server).await;
            assert!(receive(&mut host).await.is_none(), "Told before flush");
        } else {
            drop(host);
            exits_promptly(server).await;
        }
    }
}

#[tokio::test]
async fn an_undrained_host_does_not_keep_the_server_alive() {
    let (mut server, host) = accepted().await;
    let args = json!({"target":"t1", "instruction":"x".repeat(120 * 1024)});
    // More than the local socket's send buffer. The final call cannot finish.
    for id in 1..=2 {
        timeout(
            WAIT,
            ask(&mut server, json!(id), "start_child", args.clone()),
        )
        .await
        .expect("read two calls");
    }
    server.input.take();
    exits_promptly(server).await;
    drop(host);
}

#[tokio::test]
async fn signed_zero_shares_a_pending_id_and_keeps_its_spelling() {
    let (mut server, mut host) = accepted().await;
    let negative = b"{\"jsonrpc\":\"2.0\",\"method\":\"tools/call\",\"id\":-0,\"params\":{\"name\":\"list_targets\",\"arguments\":{}}}\n";
    server
        .input
        .as_mut()
        .expect("stdin")
        .write_all(negative)
        .await
        .expect("send");
    let (id, _) = call(&mut host, "list_targets").await;
    server
        .send(json!({"jsonrpc":"2.0","id":0,"method":"tools/list"}))
        .await;
    server
        .send(json!({"jsonrpc":"2.0","id":"marker","method":"tools/list"}))
        .await;
    assert_eq!(server.read().await["id"], "marker");
    write_frame(&mut host, &ToServer::Answer { id, error: false }, b"ok")
        .await
        .expect("answer");
    let line = timeout(WAIT, server.output.next_line())
        .await
        .expect("deadline")
        .expect("line")
        .expect("response");
    assert!(line.contains("\"id\":-0,"));
    assert_eq!(
        receive(&mut host).await,
        Some((FromServer::Told { id }, vec![]))
    );
    server
        .input
        .as_mut()
        .expect("stdin")
        .write_all(negative)
        .await
        .expect("reuse");
    let (id, _) = call(&mut host, "list_targets").await;
    server
        .send(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":0}}))
        .await;
    assert_eq!(
        receive(&mut host).await,
        Some((FromServer::Cancel { id }, vec![]))
    );
    server.finish().await;
}
