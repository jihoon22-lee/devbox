use crate::client::{HostClient, HostTarget, own_uid};
use crate::host::conn::admit;
use crate::host::serve::serve;
use crate::host::start::StartFile;
use crate::wire::{Entry, PROTOCOL, ToHost, write_frame};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;
use tokio::time::timeout;

#[tokio::test]
async fn a_peer_of_another_user_gets_no_answer() {
    let folder = tempfile::tempdir().expect("folder");
    let socket = folder.path().join("host.sock");
    let listener = UnixListener::bind(&socket).expect("bind");
    let start = StartFile {
        protocol: PROTOCOL,
        socket: socket.clone(),
        folder: folder.path().into(),
        prepare: Vec::new(),
        tool: "sleep 0.2; echo alive".into(),
        path: None,
        environment: Vec::new(),
    };
    let target = HostTarget {
        socket: socket.clone(),
        task: "a0123".into(),
        generation: 1,
    };
    let (greetings, taken) = mpsc::channel(1);
    let (_stop, stopped) = mpsc::channel(1);
    let peers = async {
        let mut stranger = UnixStream::connect(&socket).await.expect("connect");
        let hello = ToHost::Hello {
            protocol: PROTOCOL,
            task: "a0123".into(),
            generation: 1,
            after: 0,
        };
        write_frame(&mut stranger, &hello, &[])
            .await
            .expect("hello");
        let (stream, _) = listener.accept().await.expect("accept");
        assert!(admit(stream, own_uid() + 1).await.is_none());
        let mut said = Vec::new();
        // Closing with the greeting unread resets the connection, which gives no bytes either.
        let _ = stranger.read_to_end(&mut said).await;
        assert!(said.is_empty(), "{said:?}");

        let (connected, ()) = tokio::join!(HostClient::connect(&target, 0), async {
            let (stream, _) = listener.accept().await.expect("accept");
            let greeting = admit(stream, own_uid()).await.expect("admitted");
            greetings.send(greeting).await.expect("serving");
        });
        let (mut client, _) = connected.expect("connect");
        let mut seen = Vec::new();
        while let Some(got) = client.next().await {
            let seq = got.seq;
            let end = matches!(got.entry, Entry::End { .. });
            seen.push(got);
            if end {
                client
                    .send(ToHost::Ack { seq }, Vec::new())
                    .expect("confirm");
            }
        }
        assert!(seen.iter().any(|got| got.body == b"alive"), "{seen:?}");
    };
    let both = async { tokio::join!(serve(&start, "a0123", 1, taken, stopped), peers) };
    timeout(Duration::from_secs(60), both)
        .await
        .expect("the test is stuck");
}
