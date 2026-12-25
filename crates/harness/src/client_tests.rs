use crate::client::{
    ConnectError, Hello, HostClient, HostTarget, Received, connect_as, own_uid, peer_is,
};
use crate::wire::{
    Entry, FromHost, MAX_BODY, PROTOCOL, RefuseReason, ToHost, WireError, read_frame, write_frame,
};
use std::future::{Future, ready};
use std::time::Duration;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};

async fn soon<T>(future: impl Future<Output = T>) -> T {
    timeout(Duration::from_secs(10), future)
        .await
        .expect("the test is stuck")
}

fn host() -> (TempDir, HostTarget, UnixListener) {
    let folder = tempfile::tempdir().expect("folder");
    let socket = folder.path().join("host.sock");
    let listener = UnixListener::bind(&socket).expect("bind");
    let target = HostTarget {
        socket,
        task: "a0123".into(),
        generation: 2,
    };
    (folder, target, listener)
}

fn hello() -> FromHost {
    FromHost::Hello {
        protocol: PROTOCOL,
        task: "a0123".into(),
        generation: 2,
        host_pid: 40,
        first_seq: 1,
        next_seq: 201,
        last_write: 3,
    }
}

/// Takes one connection, reads its Hello and answers with `reply`.
async fn answer(listener: &UnixListener, reply: &FromHost) -> UnixStream {
    let (mut stream, _) = listener.accept().await.expect("accept");
    let (got, _) = read_frame::<ToHost>(&mut stream)
        .await
        .expect("read")
        .expect("hello");
    let expected = ToHost::Hello {
        protocol: PROTOCOL,
        task: "a0123".into(),
        generation: 2,
        after: 0,
    };
    assert_eq!(got, expected);
    write_frame(&mut stream, reply, &[]).await.expect("reply");
    stream
}

async fn connected(target: &HostTarget, listener: &UnixListener) -> (HostClient, UnixStream) {
    let reply = hello();
    let (client, stream) =
        soon(async { tokio::join!(HostClient::connect(target, 0), answer(listener, &reply)) })
            .await;
    (client.expect("connect").0, stream)
}

async fn frame(seq: u64, body: &[u8]) -> Vec<u8> {
    let header = FromHost::Entry {
        seq,
        at_ms: 5,
        entry: Entry::Out,
    };
    let mut bytes = Vec::new();
    write_frame(&mut bytes, &header, body).await.expect("frame");
    bytes
}

async fn put(stream: &mut UnixStream, bytes: &[u8]) {
    stream.write_all(bytes).await.expect("put");
}

async fn take(client: &mut HostClient) -> Received {
    soon(client.next()).await.expect("entry")
}

#[tokio::test]
async fn client_reads_while_it_writes() {
    let (_folder, target, listener) = host();
    let (mut client, mut stream) = connected(&target, &listener).await;
    let body = vec![7; 1024 * 1024];
    client
        .send(ToHost::Write { id: 4 }, body.clone())
        .expect("send");
    // The write is under way once its first bytes are here; the rest stays unread.
    let mut lengths = [0; 8];
    soon(stream.read_exact(&mut lengths)).await.expect("start");
    for seq in 1..=40 {
        soon(put(&mut stream, &frame(seq, b"line").await)).await;
    }
    for seq in 1..=40 {
        let got = take(&mut client).await;
        let expected = Received {
            seq,
            at_ms: 5,
            entry: Entry::Out,
            body: b"line".to_vec(),
        };
        assert_eq!(got, expected);
    }
    let header = u32::from_le_bytes([lengths[0], lengths[1], lengths[2], lengths[3]]) as usize;
    let mut rest = vec![0; header + body.len()];
    soon(stream.read_exact(&mut rest)).await.expect("rest");
    assert_eq!(&rest[header..], &body[..]);
}

#[tokio::test]
async fn cancelled_next_loses_nothing() {
    let (_folder, target, listener) = host();
    let (mut client, mut stream) = connected(&target, &listener).await;
    let (half, mut half_sent) = mpsc::channel(1);
    let (go, mut rest_wanted) = mpsc::channel(1);
    let server = tokio::spawn(async move {
        for seq in 1..=100 {
            let bytes = frame(seq, b"split in two").await;
            let (first, rest) = bytes.split_at(bytes.len() / 2);
            put(&mut stream, first).await;
            half.send(()).await.expect("half");
            rest_wanted.recv().await.expect("go");
            put(&mut stream, rest).await;
        }
        for seq in 101..=200 {
            put(&mut stream, &frame(seq, b"whole").await).await;
        }
        stream
    });
    let mut seen = Vec::new();
    let mut cancelled = 0;
    while seen.len() < 100 {
        soon(half_sent.recv()).await.expect("half");
        sleep(Duration::from_millis(1)).await;
        tokio::select! {
            biased;
            got = client.next() => panic!("half a frame made an entry: {got:?}"),
            () = ready(()) => cancelled += 1,
        }
        go.send(()).await.expect("go");
        seen.push(take(&mut client).await.seq);
    }
    while seen.len() < 200 {
        tokio::select! {
            biased;
            got = client.next() => seen.push(got.expect("entry").seq),
            () = sleep(Duration::from_millis(1)) => cancelled += 1,
        }
    }
    assert!(cancelled >= 100, "cancelled {cancelled} times");
    assert_eq!(seen, (1..=200).collect::<Vec<u64>>());
    soon(server).await.expect("server");
}

async fn refusal(target: &HostTarget, listener: &UnixListener, reply: FromHost) -> ConnectError {
    let (client, _stream) =
        soon(async { tokio::join!(HostClient::connect(target, 0), answer(listener, &reply)) })
            .await;
    client.err().expect("refused")
}

#[tokio::test]
async fn client_names_the_reason() {
    let (folder, target, listener) = host();

    let nowhere = HostTarget {
        socket: folder.path().join("missing.sock"),
        task: target.task.clone(),
        generation: 2,
    };
    let got = soon(HostClient::connect(&nowhere, 0)).await;
    assert!(matches!(got, Err(ConnectError::Absent)));

    // A socket file left behind by a host that is gone.
    let left = folder.path().join("left.sock");
    drop(std::os::unix::net::UnixListener::bind(&left).expect("bind"));
    let dead = HostTarget {
        socket: left,
        ..nowhere
    };
    let got = soon(HostClient::connect(&dead, 0)).await;
    assert!(matches!(got, Err(ConnectError::Absent)));

    let reply = FromHost::Refused {
        protocol: 1,
        reason: RefuseReason::Target,
    };
    let got = refusal(&target, &listener, reply).await;
    assert!(matches!(
        got,
        ConnectError::Refused {
            protocol: 1,
            reason: RefuseReason::Target
        }
    ));

    // An answer that is not about this task, this generation or this protocol.
    for (protocol, task, generation, expected) in [
        (PROTOCOL + 1, "a0123", 2, RefuseReason::Protocol),
        (PROTOCOL, "a9999", 2, RefuseReason::Target),
        (PROTOCOL, "a0123", 3, RefuseReason::Target),
    ] {
        let reply = FromHost::Hello {
            protocol,
            task: task.into(),
            generation,
            host_pid: 40,
            first_seq: 1,
            next_seq: 1,
            last_write: 0,
        };
        let got = refusal(&target, &listener, reply).await;
        assert!(
            matches!(got, ConnectError::Refused { reason, .. } if reason == expected),
            "{got:?}"
        );
    }

    let (client, ()) = soon(async {
        tokio::join!(HostClient::connect(&target, 0), async {
            drop(listener.accept().await.expect("accept"));
        })
    })
    .await;
    assert!(matches!(client, Err(ConnectError::Wire(_))));

    let reply = hello();
    let (got, mut stream) =
        soon(async { tokio::join!(HostClient::connect(&target, 0), answer(&listener, &reply)) })
            .await;
    let (mut client, got) = got.expect("connect");
    let expected = Hello {
        host_pid: 40,
        first_seq: 1,
        next_seq: 201,
        last_write: 3,
    };
    assert_eq!(got, expected);
    put(&mut stream, &frame(1, b"last").await).await;
    let later = r#"{"type":"entry","seq":2,"at_ms":5,"entry":{"kind":"later","new":true}}"#;
    let later: Box<serde_json::value::RawValue> = serde_json::from_str(later).expect("json");
    write_frame(&mut stream, &later, &[]).await.expect("later");
    put(&mut stream, &frame(3, b"never").await).await;
    assert_eq!(take(&mut client).await.seq, 1);
    assert!(soon(client.next()).await.is_none());
    assert!(client.unknown());
    assert!(client.send(ToHost::Ack { seq: 1 }, Vec::new()).is_err());

    // A header that is not JSON only breaks the connection.
    let (mut client, mut stream) = connected(&target, &listener).await;
    put(&mut stream, &[2, 0, 0, 0, 0, 0, 0, 0, b'n', b'o']).await;
    assert!(soon(client.next()).await.is_none());
    assert!(!client.unknown());
    // The connection is closed, not merely ignored.
    let got = soon(read_frame::<ToHost>(&mut stream)).await;
    assert!(!matches!(got, Ok(Some(_))), "{got:?}");
}

#[tokio::test(start_paused = true)]
async fn a_silent_host_is_given_up_after_five_seconds() {
    let (_folder, target, listener) = host();
    let started = tokio::time::Instant::now();
    let (client, _held) = tokio::join!(HostClient::connect(&target, 0), listener.accept());
    assert!(matches!(
        client,
        Err(ConnectError::Wire(WireError::Truncated))
    ));
    let waited = started.elapsed();
    assert_eq!(waited.as_secs(), 5, "{waited:?}");
}

#[tokio::test]
async fn both_sides_check_the_peer() {
    let (_folder, target, listener) = host();

    let (client, received) = soon(async {
        tokio::join!(connect_as(&target, 0, own_uid() + 1), async {
            let (mut stream, _) = listener.accept().await.expect("accept");
            let mut received = Vec::new();
            stream.read_to_end(&mut received).await.expect("read");
            received
        })
    })
    .await;
    assert!(matches!(client, Err(ConnectError::Foreign)));
    assert!(received.is_empty(), "the daemon said something first");

    let (client, ()) = soon(async {
        tokio::join!(HostClient::connect(&target, 0), async {
            let (stream, _) = listener.accept().await.expect("accept");
            assert!(peer_is(&stream, own_uid()));
            assert!(!peer_is(&stream, own_uid() + 1));
        })
    })
    .await;
    assert!(matches!(client, Err(ConnectError::Wire(_))));
}

#[tokio::test]
async fn unread_entries_stop_the_reading() {
    let (_folder, target, listener) = host();
    let (mut client, mut stream) = connected(&target, &listener).await;
    let mut server = tokio::spawn(async move {
        let body = vec![1; 4096];
        for seq in 1..=1000 {
            put(&mut stream, &frame(seq, &body).await).await;
        }
        stream
    });
    let early = timeout(Duration::from_millis(300), &mut server).await;
    assert!(early.is_err(), "everything was read with nobody taking it");
    for seq in 1..=1000 {
        assert_eq!(take(&mut client).await.seq, seq);
    }
    soon(server).await.expect("server");
}

#[tokio::test]
async fn send_queue_is_bounded_and_ends_with_the_client() {
    let (_folder, target, listener) = host();
    let (client, mut stream) = connected(&target, &listener).await;
    let too_big = client.send(ToHost::Write { id: 1 }, vec![0; MAX_BODY + 1]);
    assert!(matches!(too_big, Err(WireError::TooLarge)));
    let megabyte = vec![0; 1024 * 1024];
    let mut queued = 0;
    let full = loop {
        match client.send(ToHost::Write { id: queued + 1 }, megabyte.clone()) {
            Ok(()) => queued += 1,
            Err(error) => break error,
        }
        assert!(queued <= 32, "the queue has no limit");
    };
    assert!(matches!(full, WireError::TooLarge));
    assert_eq!(queued, 31);

    // What is still queued must not reach the host once the daemon has let go.
    drop(client);
    let mut arrived = Vec::new();
    soon(stream.read_to_end(&mut arrived))
        .await
        .expect("closed");
    assert!(arrived.len() < megabyte.len(), "{} bytes", arrived.len());
}
