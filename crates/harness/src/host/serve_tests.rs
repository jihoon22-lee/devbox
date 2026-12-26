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
        ask: None,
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Started,
    Settings,
    Replaced,
    BeforeSetup,
    Launcher,
    Stopped,
    Timeout,
}

pub(super) fn wait_at_check(work: &std::path::Path) {
    let gate = work.join("pause");
    if !gate.exists() {
        return;
    }
    std::fs::write(work.join("checking"), b"").expect("reached");
    let deadline = std::time::Instant::now() + Duration::from_secs(4);
    while gate.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
}

async fn after_setup(line: &str, outcome: Outcome) {
    let allowed = outcome == Outcome::Started;
    let dir = tempfile::tempdir().expect("owned");
    let owner = dir.path().join("project");
    let work = dir.path().join("worktree");
    std::fs::create_dir(&owner).expect("project");
    std::fs::create_dir(&work).expect("worktree");
    let launcher = work.join("launcher");
    for name in ["one", "two"] {
        use std::os::unix::fs::PermissionsExt;
        let file = work.join(name);
        std::fs::write(&file, "#!/bin/sh\ntouch tool-ran\n").expect("fake");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).expect("mode");
    }
    std::os::unix::fs::symlink("one", &launcher).expect("launcher");
    let socket = dir.path().join("host.sock");
    let listener = UnixListener::bind(&socket).expect("bind");
    let start = StartFile {
        ask: None,
        check: Some(crate::settings_hash::FolderCheck {
            work: work.clone(),
            work_id: crate::settings_hash::FolderId::of(&work)
                .expect("checkout")
                .to_string(),
            family: crate::adapter::Family::Claude,
            command: launcher.display().to_string(),
            home: dir.path().join("home"),
            owner: owner.clone(),
            folder_id: crate::settings_hash::FolderId::of(&owner)
                .expect("folder")
                .to_string(),
            settings: crate::adapter::FolderSettings::NotAsked,
            shown: vec![],
            expected: vec![],
            programs: vec![crate::launcher::Launcher::at(&launcher).expect("confirmed program")],
        }),
        protocol: PROTOCOL,
        socket: socket.clone(),
        folder: work.clone(),
        prepare: vec![line.into()],
        tool: "./launcher".into(),
        path: None,
        environment: vec![],
    };
    let file = dir.path().join("start.json");
    super::start::write(&file, &start).expect("write");
    let start = super::start::take(&file).expect("read");
    if outcome == Outcome::BeforeSetup {
        let old = dir.path().join("old");
        std::fs::rename(&work, &old).expect("move checkout");
        std::fs::create_dir(&work).expect("replacement");
        for file in ["one", "launcher"] {
            std::fs::rename(old.join(file), work.join(file)).expect("same launcher");
        }
    }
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
                Entry::PrepEnd { code: Some(0), .. }
                    if matches!(outcome, Outcome::Stopped | Outcome::Timeout) =>
                {
                    while !work.join("checking").exists() {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    if outcome == Outcome::Stopped {
                        client.send(ToHost::Terminate, vec![]).expect("stop");
                    } else {
                        tokio::time::pause();
                        tokio::time::advance(Duration::from_secs(11)).await;
                        tokio::time::resume();
                    }
                }
                Entry::Started { .. } => started = true,
                Entry::Err => failure = Some(String::from_utf8(got.body.to_vec()).expect("text")),
                Entry::End { .. } => client
                    .send(ToHost::Ack { seq: got.seq }, vec![])
                    .expect("ack"),
                _ => {}
            }
        }
        if matches!(outcome, Outcome::Stopped | Outcome::Timeout) {
            std::fs::remove_file(work.join("pause")).expect("release");
        }
        assert_eq!(
            work.join("prepared").exists(),
            outcome != Outcome::BeforeSetup
        );
        assert_eq!(work.join("tool-ran").exists(), allowed);
        assert_eq!(started, allowed);
        let message = "맡긴 폴더의 도구 설정이 확인한 때와 다릅니다: .claude/settings.json. 시작하지 않았습니다.";
        let expected = match outcome {
            Outcome::Started | Outcome::Stopped => None,
            Outcome::Settings => Some(message),
            Outcome::Replaced | Outcome::BeforeSetup => Some(crate::settings_hash::CHANGED_WORK),
            Outcome::Launcher => Some("맡긴 도구가 확인한 때와 다릅니다. 시작하지 않았습니다."),
            Outcome::Timeout => {
                Some("맡긴 폴더의 도구 설정을 확인하지 못했습니다. 시작하지 않았습니다.")
            }
        };
        assert_eq!(failure.as_deref(), expected);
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
        Outcome::Settings,
    )
    .await;
}

#[tokio::test]
async fn setup_leaving_settings_alone_starts_the_child() {
    after_setup("touch prepared", Outcome::Started).await;
}

#[tokio::test]
async fn a_worktree_replaced_before_setup_runs_nothing() {
    after_setup("touch prepared", Outcome::BeforeSetup).await;
}

#[tokio::test]
async fn setup_replacing_the_worktree_with_the_same_launcher_starts_nothing() {
    after_setup(
        "mv ../worktree ../old && mkdir ../worktree && mv launcher one ../worktree/ && touch ../worktree/prepared",
        Outcome::Replaced,
    ).await;
}

#[tokio::test]
async fn setup_redirecting_the_launcher_starts_nothing() {
    after_setup("touch prepared && ln -sfn two launcher", Outcome::Launcher).await;
}

#[tokio::test]
async fn stopping_during_the_check_starts_nothing() {
    after_setup("touch prepared pause", Outcome::Stopped).await;
}

#[tokio::test]
async fn a_check_that_takes_too_long_starts_nothing() {
    after_setup("touch prepared pause", Outcome::Timeout).await;
}
