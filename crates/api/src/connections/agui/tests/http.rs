use super::*;
use bytes::Bytes;
use http_body_util::{BodyExt, StreamBody};
use hyper::{Request, Response, body::Frame, server::conn::http1, service::service_fn};
use hyper_util::rt::TokioIo;
use std::convert::Infallible;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};

async fn mock(status: u16, chunks: Vec<String>) -> (Transport, oneshot::Receiver<Value>) {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind fixture");
    let endpoint = format!("http://{}/agui", listener.local_addr().expect("address"));
    let (sent, receiver) = oneshot::channel();
    tokio::spawn(async move {
        let (client, _) = listener.accept().await.expect("accept");
        let sent = std::sync::Mutex::new(Some(sent));
        let service = service_fn(move |req: Request<hyper::body::Incoming>| {
            let sender = sent.lock().expect("lock").take().expect("only one send");
            let frames = chunks
                .clone()
                .into_iter()
                .map(|chunk| Ok::<_, Infallible>(Frame::data(Bytes::from(chunk))));
            async move {
                assert_eq!(req.method(), "POST");
                assert_eq!(req.headers()["accept"], "text/event-stream");
                let body = req.into_body().collect().await.expect("request").to_bytes();
                let _ = sender.send(parse_json(&body).expect("request JSON"));
                let response = Response::builder()
                    .status(status)
                    .header("content-type", "text/event-stream; charset=utf-8")
                    .body(StreamBody::new(futures::stream::iter(frames)))
                    .expect("response");
                Ok::<_, Infallible>(response)
            }
        });
        let _ = http1::Builder::new()
            .keep_alive(false)
            .serve_connection(TokioIo::new(client), service)
            .await;
    });
    (Transport::fixture(&endpoint, None), receiver)
}

#[tokio::test]
async fn consumes_split_sse_events_and_resumes_without_resending_conversation_or_tools() {
    let chunks = vec![
        format!(
            ": keepalive\n\ndata: {}\n\ndata: {{\"type\":\"TEXT_MESSAGE_CHUNK\",",
            start()
        ),
        "\"messageId\":\"m\",\"delta\":\"결과\"}\r\n\r".into(),
        format!("\ndata: {}\n\n", finish()),
    ];
    let (t, body) = mock(200, chunks).await;
    let (tx, _rx) = mpsc::channel(16);
    let result = run(
        &t,
        &resume(),
        Some(&interrupted()),
        initial(),
        tx,
        CancellationToken::new(),
    )
    .await
    .expect("SSE");
    assert_eq!(result.events[0].text, "결과");
    let request = body.await.expect("posted");
    assert_eq!(request["threadId"], "thread");
    assert_eq!(request["runId"], "current");
    assert_eq!(request["messages"], json!([]));
    assert_eq!(
        request["resume"],
        json!([
            {"interruptId":"note","status":"cancelled"},
            {"interruptId":"confirm","status":"resolved","payload":false}
        ])
    );
    assert!(!request.to_string().contains("continue?"));
    assert!(request.get("tools").is_none_or(|v| v == &json!([])));
}

#[tokio::test]
async fn eof_without_a_blank_line_never_commits_a_terminal_frame_or_retries() {
    let chunks = vec![format!(
        "data: {}\n\ndata: {}\n\ndata: {}\n",
        start(),
        json!({"type":"TEXT_MESSAGE_CHUNK","messageId":"m","delta":"partial"}),
        finish()
    )];
    let (t, body) = mock(200, chunks).await;
    let (tx, mut rx) = mpsc::channel(16);
    assert_eq!(
        run(&t, &input(), None, initial(), tx, CancellationToken::new()).await,
        Err(ExternalFault::Disconnected)
    );
    let request = body.await.expect("posted");
    assert_eq!(request["protocolVersion"], "1.0");
    assert_eq!(request["messages"][0]["content"], "check");
    let mut partial = false;
    while let Some(snapshot) = rx.recv().await {
        assert_ne!(snapshot.state, ExternalState::Completed);
        partial |= snapshot.events.iter().any(|e| e.text == "partial");
    }
    assert!(partial);
}

#[tokio::test]
async fn distinguishes_refused_http_requests_from_uncertain_delivery() {
    for (code, fault) in [
        (401, ExternalFault::Auth),
        (403, ExternalFault::Auth),
        (404, ExternalFault::NotFound),
        (400, ExternalFault::Rejected),
        (503, ExternalFault::Disconnected),
    ] {
        let (t, posted) = mock(code, Vec::new()).await;
        let (tx, _rx) = mpsc::channel(2);
        assert_eq!(
            run(&t, &input(), None, initial(), tx, CancellationToken::new()).await,
            Err(fault)
        );
        assert!(posted.await.is_ok());
    }
}

#[tokio::test]
async fn cancellation_stops_the_local_reader_without_claiming_the_peer_stopped() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.expect("bind");
    let endpoint = format!("http://{}/agui", listener.local_addr().expect("address"));
    let t = Transport::fixture(&endpoint, None);
    let (tx, mut rx) = mpsc::channel(4);
    let token = CancellationToken::new();
    let exchange = async {
        let work = input();
        let reader = run(&t, &work, None, initial(), tx, token.clone());
        let peer = async {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buffer = [0; 4096];
            assert!(socket.read(&mut buffer).await.expect("read") > 0);
            let frame = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {}\n\n",
                start()
            );
            socket.write_all(frame.as_bytes()).await.expect("start");
            let current = rx.recv().await.expect("live snapshot");
            assert_eq!(current.state, ExternalState::Working);
            token.cancel();
            while let Some(snapshot) = rx.recv().await {
                assert_eq!(snapshot.state, ExternalState::Working);
            }
        };
        let (result, ()) = tokio::join!(reader, peer);
        assert_eq!(result, Err(ExternalFault::Canceled));
    };
    timeout(Duration::from_secs(5), exchange)
        .await
        .expect("cancellable reader");
}

#[tokio::test(start_paused = true)]
async fn a_late_failure_after_the_success_frame_wins_before_eof() {
    use futures::StreamExt;
    let success = format!("data: {}\n\ndata: {}\n\n", start(), finish());
    let chunks =
        futures::stream::iter([Ok(Bytes::from(success))]).chain(futures::stream::once(async {
            tokio::time::sleep(Duration::from_secs(2)).await;
            Ok(Bytes::from_static(
                b"data: {\"type\":\"RUN_ERROR\",\"message\":\"late failure\"}\n\n",
            ))
        }));
    let (tx, mut rx) = mpsc::channel(4);
    let mut stream = Stream::new(initial());
    read(chunks, &mut stream, &tx).await.expect("clean EOF");
    let result = stream.finish().expect("failure reported");
    assert_eq!(result.state, ExternalState::Failed);
    assert!(result.events.iter().any(|row| row.text == "late failure"));
    assert!(rx.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn a_peer_that_never_closes_the_body_cannot_confirm_a_result() {
    use futures::StreamExt;
    let finished = format!("data: {}\n\ndata: {}\n\n", start(), finish());
    let chunks =
        futures::stream::iter([Ok(Bytes::from(finished))]).chain(futures::stream::pending());
    let (tx, mut rx) = mpsc::channel(4);
    let mut stream = Stream::new(initial());
    let before = Instant::now();
    assert_eq!(
        read(chunks, &mut stream, &tx).await,
        Err(ExternalFault::Disconnected)
    );
    assert!((Duration::from_secs(5)..=Duration::from_secs(10)).contains(&before.elapsed()));
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn ignores_sse_routing_fields_even_when_the_generic_parser_would_reject_them() {
    let chunks = vec![
        format!(
            "\u{feff}id: a\0b\r\nretry: not-a-number\r\nevent: {}\r\ndata: {}\r\n\r\n",
            "x".repeat(500),
            start()
        ),
        "data: {\"type\":\"TEXT_MESSAGE_CHUNK\",\r\n: hint\r\nretry: 9999999999999\r\n".into(),
        "data: \"messageId\":\"msg\",\"delta\":\"결과\"}\r\r".into(),
        format!("id: {}\ndata: {}\n\n", "a".repeat(8192), finish()),
    ];
    let (t, _posted) = mock(200, chunks).await;
    let (tx, _rx) = mpsc::channel(4);
    let result = run(&t, &input(), None, initial(), tx, CancellationToken::new())
        .await
        .expect("data fields only");
    assert_eq!(result.state, ExternalState::Completed);
    assert_eq!(result.events[0].text, "결과");
}

#[tokio::test]
async fn split_bom_utf8_and_crlf_stay_valid_and_trailing_partial_data_is_not_committed() {
    let frames = format!(
        "\u{feff}data: {}\r\n\r\ndata: {}\r\n\r\ndata: {}\r\n\r\n",
        start(),
        json!({"type":"TEXT_MESSAGE_CHUNK","messageId":"m","delta":"한글"}),
        finish()
    );
    let (tx, _rx) = mpsc::channel(4);
    for (tail, expected) in [
        (&b""[..], Ok(())),
        (
            &b"data: {\"type\":\"RUN_ERROR\",\"message\":\"lost\"}\n"[..],
            Err(ExternalFault::Disconnected),
        ),
        (&b"data: \xff\n\n"[..], Err(ExternalFault::Protocol)),
    ] {
        let bytes = frames.bytes().chain(tail.iter().copied());
        let chunks = futures::stream::iter(bytes.map(|byte| Ok(Bytes::from(vec![byte]))));
        let mut stream = Stream::new(initial());
        assert_eq!(read(chunks, &mut stream, &tx).await, expected);
        assert_eq!(stream.snapshot.events[0].text, "한글");
    }
}

#[tokio::test]
async fn ignored_metadata_also_consumes_the_exchange_byte_budget() {
    let opening = Bytes::from(format!("data: {}\n\n", start()));
    let oversized = Bytes::from(format!(
        "event: {}\n\ndata: {}\n\n",
        "x".repeat(MAX_BODY),
        finish()
    ));
    let chunks = futures::stream::iter([Ok(opening), Ok(oversized)]);
    let (tx, _rx) = mpsc::channel(4);
    let mut stream = Stream::new(initial());
    assert_eq!(
        read(chunks, &mut stream, &tx).await,
        Err(ExternalFault::TooLarge)
    );
}
