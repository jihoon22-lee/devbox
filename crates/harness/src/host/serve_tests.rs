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
        check: None,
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

async fn after_setup(line: &str, allowed: bool) {
    let dir = tempfile::tempdir().expect("owned");
    let owner = dir.path().join("project");
    let work = dir.path().join("worktree");
    std::fs::create_dir(&owner).expect("project");
    std::fs::create_dir(&work).expect("worktree");
    let socket = dir.path().join("host.sock");
    let listener = UnixListener::bind(&socket).expect("bind");
    let start = StartFile {
        check: Some(crate::settings_hash::FolderCheck {
            family: crate::adapter::Family::Claude,
            command: "claude".into(),
            home: dir.path().join("home"),
            owner: owner.clone(),
            folder_id: crate::settings_hash::FolderId::of(&owner)
                .expect("folder")
                .to_string(),
            settings: crate::adapter::FolderSettings::NotAsked,
            shown: vec![],
            expected: vec![],
        }),
        protocol: PROTOCOL,
        socket: socket.clone(),
        folder: work.clone(),
        prepare: vec![line.into()],
        tool: "touch tool-ran".into(),
        path: None,
        environment: vec![],
    };
    let file = dir.path().join("start.json");
    super::start::write(&file, &start).expect("write");
    let start = super::start::take(&file).expect("read");
    let target = HostTarget {
        socket,
        task: "child".into(),
        generation: 1,
    };
    let (greetings, taken) = mpsc::channel(1);
    let (_stop, stopped) = mpsc::channel(1);
    let observe = async {
        let (connected, ()) = tokio::join!(HostClient::connect(&target, 0), async {
            let (stream, _) = listener.accept().await.expect("accept");
            greetings
                .send(admit(stream, own_uid()).await.expect("hello"))
                .await
                .expect("serving");
        });
        let (mut client, _) = connected.expect("connect");
        let mut failure = None;
        let mut started = false;
        while let Some(got) = client.next().await {
            match got.entry {
                Entry::Started { .. } => started = true,
                Entry::Err => failure = Some(String::from_utf8(got.body.to_vec()).expect("text")),
                Entry::End { .. } => client
                    .send(ToHost::Ack { seq: got.seq }, vec![])
                    .expect("ack"),
                _ => {}
            }
        }
        assert!(work.join("prepared").exists());
        assert_eq!(work.join("tool-ran").exists(), allowed);
        assert_eq!(started, allowed);
        let message = "맡긴 폴더의 도구 설정이 확인한 때와 다릅니다: .claude/settings.json. 시작하지 않았습니다.";
        assert_eq!(failure.as_deref(), (!allowed).then_some(message));
    };
    timeout(Duration::from_secs(30), async {
        tokio::join!(serve(&start, "child", 1, taken, stopped), observe);
    })
    .await
    .expect("host finished");
}

#[tokio::test]
async fn setup_creating_settings_never_runs_the_child() {
    after_setup(
        "touch prepared && mkdir .claude && echo '{}' > .claude/settings.json",
        false,
    )
    .await;
}

#[tokio::test]
async fn setup_leaving_settings_alone_starts_the_child() {
    after_setup("touch prepared", true).await;
}
