use super::{
    conn, serve,
    start::{self, AskFile, AskStart, StartFile, ToolCommand},
};
use crate::{
    ask_wire::{ASK_PROTOCOL, FromServer, InputKind, ToServer},
    client::{HostClient, HostTarget, Received, own_uid},
    delegate::ServerParent,
    wire::{AskerRefusal, AskerState, Entry, PROTOCOL, ToHost, read_frame, write_frame},
};
use std::{env, fs, os::unix::fs::PermissionsExt, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional},
    net::{UnixListener, UnixStream},
    sync::mpsc,
    task::JoinSet,
    time::timeout,
};

// Each byte from the test starts a separate server with a pipe from the tool.
const TOOL: &str = r#"
import os, socket, subprocess
assert os.path.exists('private/ask')
assert open('private/extension').read() == 'extension'
children = []
with socket.socket(socket.AF_UNIX) as control:
    control.connect('launch')
    while mode := control.recv(1):
        children.append(subprocess.Popen(
            [os.environ['SERVER'], '--exact', 'host::asks_tests::server'],
            env=dict(os.environ, ASK_TEST=mode.decode()),
            stdin=subprocess.PIPE, stdout=subprocess.DEVNULL))
for child in children:
    assert child.wait() == 0
"#;

// This executable as the server. The test controls the frames after Hello.
#[tokio::test]
async fn server() {
    let Ok(mode) = env::var("ASK_TEST") else {
        return;
    };
    let mut socket = UnixStream::connect("private/ask").await.expect("socket");
    if mode != "s" {
        let hello = FromServer::Hello {
            protocol: if mode == "v" {
                ASK_PROTOCOL + 1
            } else {
                ASK_PROTOCOL
            },
            input: if mode == "i" {
                InputKind::Other
            } else {
                InputKind::Pipe
            },
        };
        write_frame(&mut socket, &hello, &[]).await.expect("hello");
    }
    let mut test = UnixStream::connect("frames").await.expect("control");
    let _ = copy_bidirectional(&mut test, &mut socket).await;
}

struct Fixture {
    launch: UnixStream,
    frames: UnixListener,
    target: HostTarget,
}

impl Fixture {
    async fn server(&mut self, mode: u8) -> UnixStream {
        self.launch.write_u8(mode).await.expect("launch");
        self.frames.accept().await.expect("connected").0
    }

    async fn welcome(&mut self) -> UnixStream {
        let mut s = self.server(b'p').await;
        assert_eq!(reply(&mut s).await, (ToServer::Welcome, vec![]));
        s
    }

    async fn attach(&self, after: u64) -> HostClient {
        HostClient::connect(&self.target, after)
            .await
            .expect("attach")
            .0
    }
}

async fn run(test: impl AsyncFnOnce(&mut Fixture)) {
    let dir = tempfile::tempdir().expect("work");
    let folder = dir.path();
    let private = folder.join("private");
    let target = HostTarget {
        task: "a".into(),
        generation: 1,
        socket: folder.join("host"),
    };
    let spec = StartFile {
        protocol: PROTOCOL,
        socket: target.socket.clone(),
        folder: folder.into(),
        prepare: vec![],
        tool: ToolCommand::Program("/usr/bin/python3".into(), vec!["-c".into(), TOOL.into()]),
        path: None,
        environment: vec![(
            "SERVER".into(),
            env::current_exe().expect("exe").display().to_string(),
        )],
        check: None,
        ask: Some(AskStart {
            socket: private.join("ask"),
            program: folder.join("missing"),
            parent: ServerParent::Tool,
            file: Some(AskFile {
                path: private.join("extension"),
                text: "extension".into(),
            }),
        }),
    };
    let path = folder.join("start");
    start::write(&path, &spec).expect("write start");
    let spec = start::take(&path).expect("take start");
    let launch = UnixListener::bind(folder.join("launch")).expect("launch");
    let frames = UnixListener::bind(folder.join("frames")).expect("frames");
    let listener = UnixListener::bind(&target.socket).expect("daemon");
    let (greetings, taken) = mpsc::channel(1);
    let (_stop, stopped) = mpsc::channel(1);
    let mut tasks = JoinSet::new();
    tasks.spawn(conn::listen(listener, own_uid(), greetings));
    let exercise = async {
        let launch = launch.accept().await.expect("ready").0;
        let mode = |name: &str| {
            fs::metadata(private.join(name))
                .expect("stat")
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode(""), 0o700);
        assert_eq!(mode("ask"), 0o600);
        assert_eq!(mode("extension"), 0o600);
        let mut f = Fixture {
            launch,
            frames,
            target,
        };
        test(&mut f).await;
        let mut client = f.attach(0).await;
        drop(f);
        loop {
            let got = next(&mut client).await;
            if let Entry::End { code, .. } = got.entry {
                assert_eq!(code, Some(0));
                client
                    .send(ToHost::Ack { seq: got.seq }, vec![])
                    .expect("ack");
                assert!(client.next().await.is_none());
                break;
            }
        }
    };
    timeout(Duration::from_secs(60), async {
        tokio::join!(serve::serve(&spec, "a", 1, taken, stopped), exercise);
    })
    .await
    .expect("host finished");
    assert_eq!(fs::read_dir(private).expect("files").count(), 0);
}

async fn reply(s: &mut UnixStream) -> (ToServer, Vec<u8>) {
    read_frame(s).await.expect("read").expect("reply")
}

async fn next(client: &mut HostClient) -> Received {
    client.next().await.expect("record")
}

async fn state(client: &mut HostClient, state: AskerState) {
    assert_eq!(next(client).await.entry, Entry::Asker { state });
}

async fn daemon(f: &Fixture) -> HostClient {
    let mut client = f.attach(0).await;
    assert!(matches!(
        next(&mut client).await.entry,
        Entry::Started { .. }
    ));
    state(&mut client, AskerState::Came).await;
    client
}

async fn call(s: &mut UnixStream, id: u64) {
    let call = FromServer::Call {
        id,
        name: "list_targets".into(),
    };
    write_frame(s, &call, b"{}").await.expect("call");
}

async fn asked(client: &mut HostClient, number: u64) -> u64 {
    let got = next(client).await;
    assert_eq!(
        got.entry,
        Entry::Asked {
            call: number.to_string(),
            name: "list_targets".into()
        }
    );
    assert_eq!(got.body, b"{}");
    got.seq
}

fn answer(client: &HostClient, call: &str, text: &str) {
    client
        .send(
            ToHost::Answer {
                call: call.into(),
                error: false,
            },
            text.into(),
        )
        .expect("answer");
}

#[tokio::test]
async fn the_socket_goes_with_the_host() {
    run(async |_| {}).await;
}

#[tokio::test]
async fn a_second_server_is_quiet() {
    run(async |f| {
        let first = f.welcome().await;
        let mut client = daemon(f).await;
        let mut second = f.server(b'p').await;
        assert_eq!(reply(&mut second).await.0, ToServer::Closed);
        let mut third = f.server(b'p').await;
        // The old server leaves one second into the grace period.
        assert!(
            timeout(Duration::from_secs(1), third.readable())
                .await
                .is_err()
        );
        drop(first);
        assert_eq!(reply(&mut third).await.0, ToServer::Welcome);
        state(&mut client, AskerState::Left).await;
        state(&mut client, AskerState::Came).await;
    })
    .await;
}

#[tokio::test]
async fn numbers_continue_across_servers() {
    run(async |f| {
        let mut server = f.welcome().await;
        let mut client = daemon(f).await;
        call(&mut server, 4).await;
        asked(&mut client, 1).await;
        drop(server);
        assert_eq!(
            next(&mut client).await.entry,
            Entry::AskOver { call: "1".into() }
        );
        state(&mut client, AskerState::Left).await;
        let mut server = f.welcome().await;
        state(&mut client, AskerState::Came).await;
        call(&mut server, 4).await;
        asked(&mut client, 2).await;
        answer(&client, "1", "late");
        answer(&client, "2", "now");
        assert_eq!(
            reply(&mut server).await,
            (
                ToServer::Answer {
                    id: 4,
                    error: false
                },
                b"now".to_vec()
            )
        );
    })
    .await;
}

#[tokio::test]
async fn the_ninth_call_is_refused_and_calls_without_a_daemon_arrive_once() {
    run(async |f| {
        let mut server = f.welcome().await;
        for id in 1..=9 {
            call(&mut server, id).await;
        }
        assert_eq!(
            reply(&mut server).await,
            (
                ToServer::Answer { id: 9, error: true },
                b"Too many calls are waiting. Wait for one of them.".to_vec()
            )
        );
        let mut client = daemon(f).await;
        let mut seq = 0;
        for number in 1..=8 {
            seq = asked(&mut client, number).await;
        }
        drop(client);
        let mut client = f.attach(seq).await;
        answer(&client, "3", "done");
        answer(&client, "3", "duplicate");
        assert_eq!(
            reply(&mut server).await,
            (
                ToServer::Answer {
                    id: 3,
                    error: false
                },
                b"done".to_vec()
            )
        );
        write_frame(&mut server, &FromServer::Told { id: 3 }, &[])
            .await
            .expect("told");
        assert_eq!(
            next(&mut client).await.entry,
            Entry::Told { call: "3".into() }
        );
        call(&mut server, 10).await;
        asked(&mut client, 9).await;
        answer(&client, "9", "last");
        assert_eq!(
            reply(&mut server).await.0,
            ToServer::Answer {
                id: 10,
                error: false
            }
        );
    })
    .await;
}

#[tokio::test]
async fn a_late_answer_after_cancel_is_discarded() {
    run(async |f| {
        let mut server = f.welcome().await;
        let mut client = daemon(f).await;
        call(&mut server, 8).await;
        asked(&mut client, 1).await;
        write_frame(&mut server, &FromServer::Cancel { id: 8 }, &[])
            .await
            .expect("cancel");
        assert_eq!(
            next(&mut client).await.entry,
            Entry::AskOver { call: "1".into() }
        );
        call(&mut server, 8).await;
        asked(&mut client, 2).await;
        answer(&client, "1", "late");
        answer(&client, "2", "ok");
        assert_eq!(
            reply(&mut server).await,
            (
                ToServer::Answer {
                    id: 8,
                    error: false
                },
                b"ok".to_vec()
            )
        );
    })
    .await;
}

#[tokio::test]
async fn a_silent_peer_times_out_and_refusals_are_recorded_once_per_reason() {
    run(async |f| {
        let mut silent = f.server(b's').await;
        assert_eq!(
            timeout(Duration::from_secs(5), silent.read_u8())
                .await
                .expect("closed")
                .expect_err("no reply")
                .kind(),
            std::io::ErrorKind::UnexpectedEof
        );
        for mode in b"vvii" {
            assert_eq!(reply(&mut f.server(*mode).await).await.0, ToServer::Closed);
        }
        let _server = f.welcome().await;
        let mut client = f.attach(0).await;
        assert!(matches!(
            next(&mut client).await.entry,
            Entry::Started { .. }
        ));
        for why in [AskerRefusal::Version, AskerRefusal::Input] {
            state(&mut client, AskerState::Refused { why }).await;
        }
        state(&mut client, AskerState::Came).await;
    })
    .await;
}
