mod support;
use devbox_protocol::stream::STREAM_WINDOW;
use devbox_protocol::system::{Ping, PingParams};
use std::time::Duration;
use support::{TestDaemon, bounded};

#[tokio::test]
async fn stalled_stream_preserves_ping_and_resumes_on_small_credit() {
    let daemon = TestDaemon::start();
    let client = daemon.client().await;
    let stream =
        bounded(client.open_stream("debug.echo", serde_json::json!({"bytes": 4 * 1024 * 1024})))
            .await
            .expect("fixture operation succeeds");
    let initial = stream.read_available(Duration::from_millis(150)).await;
    assert_eq!(initial.len(), STREAM_WINDOW as usize);
    bounded(client.call::<Ping>(&PingParams {}))
        .await
        .expect("fixture operation succeeds");
    stream
        .credit(1024)
        .await
        .expect("fixture operation succeeds");
    assert_eq!(
        stream
            .read_available(Duration::from_millis(150))
            .await
            .len(),
        1024
    );
    client
        .close_channel()
        .await
        .expect("fixture operation succeeds");
    assert!(stream.wait_end(Duration::from_secs(2)).await);
}
#[tokio::test]
async fn input_fin_flushes_echo_before_end_and_client_drop_closes_stream() {
    let daemon = TestDaemon::start();
    let client = daemon.client().await;
    let stream = bounded(client.open_stream("debug.echo", serde_json::json!({"bytes": 0})))
        .await
        .expect("fixture operation succeeds");
    stream
        .write(b"hello")
        .await
        .expect("fixture operation succeeds");
    stream
        .finish_input()
        .await
        .expect("fixture operation succeeds");
    assert_eq!(
        stream.read_available(Duration::from_secs(2)).await,
        b"hello"
    );
    assert!(stream.wait_end(Duration::from_secs(2)).await);
    let next = bounded(client.open_stream("debug.echo", serde_json::json!({"bytes": 0})))
        .await
        .expect("fixture operation succeeds");
    drop(client);
    assert!(next.wait_end(Duration::from_secs(2)).await);
}

#[tokio::test]
async fn closing_and_dropping_stalled_streams_preserve_sibling_stream_and_rpc() {
    let daemon = TestDaemon::start();
    let client = daemon.client().await;
    for explicitly_close in [true, false] {
        let stalled = bounded(client.open_stream(
            "debug.echo",
            serde_json::json!({"bytes": STREAM_WINDOW + 1}),
        ))
        .await
        .expect("open stalled stream");
        assert_eq!(
            stalled
                .read_available(Duration::from_millis(100))
                .await
                .len(),
            STREAM_WINDOW as usize
        );
        if explicitly_close {
            stalled.close().await.expect("close only stream");
            assert!(stalled.wait_end(Duration::from_secs(1)).await);
        }
        drop(stalled);
        bounded(client.call::<Ping>(&PingParams {}))
            .await
            .expect("connection remains usable");
        let sibling = bounded(client.open_stream("debug.echo", serde_json::json!({"bytes":0})))
            .await
            .expect("open sibling stream");
        sibling.write(b"still alive").await.expect("write sibling");
        sibling
            .finish_input()
            .await
            .expect("half close sibling input");
        assert_eq!(
            sibling.read_available(Duration::from_secs(1)).await,
            b"still alive"
        );
    }
}

#[tokio::test]
async fn dropping_client_stream_releases_credit_stalled_server_producer() {
    use devbox_daemon::{outbox::Outbox, streams::Streams};
    use devbox_protocol::frame::{FrameCodec, FrameKind};
    use devbox_protocol::message::{ClientMessage, ServerMessage, json_frame, parse_json};
    use futures::{SinkExt, StreamExt};
    use std::sync::Arc;
    use tokio_util::codec::Framed;
    use tokio_util::sync::CancellationToken;
    let temp = tempfile::tempdir().expect("fixture directory");
    let socket = temp.path().join("stream.sock");
    let listener = tokio::net::UnixListener::bind(&socket).expect("fixture socket");
    let registry = Streams::default();
    let queue = Arc::new(Outbox::default());
    let generation = CancellationToken::new();
    let ends = registry
        .opener(0, generation.clone(), queue.clone())
        .open()
        .expect("open stream");
    let closed = ends.tx.closed();
    let (input_seen, input_received) = tokio::sync::oneshot::channel();
    let server_registry = registry.clone();
    let server_queue = queue.clone();
    let server = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.expect("accept");
        let (mut sink, mut source) = Framed::new(socket, FrameCodec::default()).split();
        let request = source.next().await.expect("request").expect("frame");
        let ClientMessage::Request { id, .. } = parse_json(&request).expect("request JSON") else {
            panic!("expected request")
        };
        sink.send(json_frame(
            0,
            &ServerMessage::Response {
                id,
                result: Some(
                    serde_json::value::to_raw_value(&devbox_protocol::StreamOpened {
                        stream_id: ends.id,
                    })
                    .expect("result"),
                ),
                error: None,
                diagnostic_id: None,
            },
        ))
        .await
        .expect("response");
        let writer = tokio::spawn(async move {
            while let Some(frame) = queue.next().await {
                if sink.send(frame.frame).await.is_err() {
                    break;
                }
            }
        });
        let producer = tokio::spawn(async move {
            let _input = ends.input;
            ends.tx.write(&vec![b'x'; STREAM_WINDOW as usize + 1]).await
        });
        let mut input_seen = Some(input_seen);
        while let Some(Ok(frame)) = source.next().await {
            if frame.kind == FrameKind::Stream {
                let (id, flags, _) =
                    devbox_protocol::stream::parse_stream(&frame.body).expect("stream body");
                server_registry
                    .input(
                        0,
                        id,
                        flags & devbox_protocol::stream::FLAG_FIN != 0,
                        frame.body.slice(5..),
                    )
                    .expect("input");
                if let Some(seen) = input_seen.take() {
                    let _ = seen.send(());
                }
            } else if frame.kind == FrameKind::Control {
                let control: devbox_protocol::message::Control =
                    parse_json(&frame).expect("control JSON");
                match control {
                    devbox_protocol::message::Control::StreamClose { stream } => {
                        server_registry
                            .close(frame.channel, stream, &server_queue)
                            .expect("close owned stream");
                        if let Some(seen) = input_seen.take() {
                            let _ = seen.send(());
                        }
                    }
                    _ => panic!("unexpected control"),
                }
            } else {
                break;
            }
        }
        generation.cancel();
        server_registry.close_all();
        producer
            .await
            .expect("producer")
            .expect_err("closed producer");
        writer.abort();
    });
    let client = devbox_cli::client::Client::connect_without_hello(&socket)
        .await
        .expect("client");
    let stream = client
        .open_stream(
            "debug.echo",
            serde_json::json!({"bytes": STREAM_WINDOW + 1}),
        )
        .await
        .expect("stream");
    assert_eq!(
        stream
            .read_available(Duration::from_millis(100))
            .await
            .len(),
        STREAM_WINDOW as usize
    );
    drop(stream);
    let _ = tokio::time::timeout(Duration::from_millis(100), input_received).await;
    let released = tokio::time::timeout(Duration::from_millis(100), closed.cancelled())
        .await
        .is_ok();
    drop(client);
    tokio::time::timeout(Duration::from_secs(2), server)
        .await
        .expect("server cleanup")
        .expect("server");
    assert!(
        released,
        "dropping a stream must release its stalled producer while Client remains alive"
    );
}
