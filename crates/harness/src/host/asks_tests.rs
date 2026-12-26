use super::{
    buffer::Buffer,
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
    run_with_buffer(Buffer::default(), test).await;
}

async fn run_with_buffer(buffer: Buffer, test: impl AsyncFnOnce(&mut Fixture)) {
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
            client
                .send(ToHost::Ack { seq: got.seq }, vec![])
                .expect("ack");
            if let Entry::End { code, .. } = got.entry {
                assert_eq!(code, Some(0));
                assert!(client.next().await.is_none());
                break;
            }
        }
    };
    timeout(Duration::from_secs(60), async {
        tokio::join!(
            serve::serve_with_buffer(&spec, "a", 1, taken, stopped, buffer),
            exercise
        );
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

// codex-sub-5:87 starts a second server from the same tool, with its own pipe.
#[tokio::test]
async fn an_inner_agent_has_no_tools() {
    run(async |f| {
        let mut parent = f.welcome().await;
        let mut client = daemon(f).await;
        let mut inner = f.server(b'p').await;
        assert_eq!(reply(&mut inner).await, (ToServer::Closed, vec![]));
        call(&mut parent, 1).await;
        asked(&mut client, 1).await;
        answer(&client, "1", "parent");
        assert_eq!(reply(&mut parent).await.1, b"parent");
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

#[tokio::test]
async fn offline_cancellations_wait_for_replay_space() {
    let mut bounded = false;
    run_with_buffer(Buffer::with_limit(1024), async |f| {
        let mut server = f.welcome().await;
        for id in 1..=12 {
            call(&mut server, id).await;
            write_frame(&mut server, &FromServer::Cancel { id }, &[])
                .await
                .expect("cancel");
        }
        // The ninth refusal is a marker after all twelve pairs. No room for it yet.
        for id in 13..=21 {
            call(&mut server, id).await;
        }
        let mut marker = Box::pin(reply(&mut server));
        let early = timeout(Duration::from_secs(1), &mut marker).await.ok();
        let paused = early.is_none();
        let (mut client, hello) = HostClient::connect(&f.target, 0).await.expect("attach");
        assert!(matches!(
            next(&mut client).await.entry,
            Entry::Started { .. }
        ));
        state(&mut client, AskerState::Came).await;
        let mut seq = 2;
        for number in 1..=20 {
            assert_eq!(asked(&mut client, number).await, seq + 1);
            seq += 1;
            client.send(ToHost::Ack { seq }, vec![]).expect("ack call");
            if number <= 12 {
                let over = next(&mut client).await;
                assert_eq!(over.seq, seq + 1);
                assert_eq!(
                    over.entry,
                    Entry::AskOver {
                        call: number.to_string()
                    }
                );
                seq = over.seq;
                client
                    .send(ToHost::Ack { seq }, vec![])
                    .expect("ack cancel");
            }
        }
        let refusal = match early {
            Some(reply) => reply,
            None => marker.as_mut().await,
        };
        drop(marker);
        assert_eq!(
            refusal.0,
            ToServer::Answer {
                id: 21,
                error: true
            }
        );
        drop(client);
        let mut resumed = f.attach(seq).await;
        write_frame(&mut server, &FromServer::Cancel { id: 13 }, &[])
            .await
            .expect("cancel");
        assert_eq!(
            next(&mut resumed).await.entry,
            Entry::AskOver { call: "13".into() }
        );
        bounded = paused && hello.next_seq <= 9;
    })
    .await;
    assert!(
        bounded,
        "offline calls continued after the replay budget filled"
    );
}

#[tokio::test]
async fn a_second_live_call_with_the_same_number_ends_the_exchange() {
    for count in [1, 8] {
        let mut disconnected = false;
        run(async |f| {
            let mut server = f.welcome().await;
            for id in 1..=count {
                call(&mut server, id).await;
            }
            call(&mut server, 1).await;
            // A duplicate must close even at capacity, never send an ambiguous refusal.
            let closed = read_frame::<ToServer>(&mut server).await.expect("socket");
            drop(server);
            let mut client = daemon(f).await;
            for number in 1..=count {
                asked(&mut client, number).await;
            }
            for number in 1..=count {
                assert_eq!(
                    next(&mut client).await.entry,
                    Entry::AskOver {
                        call: number.to_string()
                    }
                );
            }
            state(&mut client, AskerState::Left).await;
            let mut server = f.welcome().await;
            state(&mut client, AskerState::Came).await;
            call(&mut server, 1).await;
            asked(&mut client, count + 1).await;
            disconnected = closed.is_none();
        })
        .await;
        assert!(disconnected, "duplicate live ID received a reply");
    }
}

#[tokio::test]
async fn an_unreadable_tool_pipe_refuses_once_and_drops_the_endpoint() {
    let dir = tempfile::tempdir().expect("fixture");
    let socket = dir.path().join("ask");
    let extension = dir.path().join("extension");
    let spec = StartFile {
        protocol: PROTOCOL,
        socket: dir.path().join("host"),
        folder: dir.path().into(),
        prepare: vec![],
        tool: ToolCommand::Program("/bin/true".into(), vec![]),
        path: None,
        environment: vec![],
        check: None,
        ask: Some(AskStart {
            socket: socket.clone(),
            program: dir.path().join("missing"),
            parent: ServerParent::Tool,
            file: Some(AskFile {
                path: extension.clone(),
                text: "extension".into(),
            }),
        }),
    };
    let (mut proc, stdin, asks) =
        super::asks::start_with_stat(&spec, |_| Err(rustix::io::Errno::BADF)).expect("tool");
    drop(stdin);
    assert!(proc.child.wait().await.expect("reap").success());
    let mut buffer = Buffer::default();
    let absent = !socket.exists() && !extension.exists();
    asks.expect("refusal").finish(&mut buffer, 0);
    assert_eq!(buffer.len(), 1);
    assert_eq!(
        buffer.after(0).expect("record").entry,
        Entry::Asker {
            state: AskerState::Refused {
                why: AskerRefusal::Input
            }
        }
    );
    assert!(absent);
}

#[tokio::test]
async fn refused_peers_close_while_replay_is_full() {
    // Started and Came fill the buffer. Refuse more than the event queue holds.
    run_with_buffer(Buffer::with_limit(256), async |f| {
        let mut server = f.welcome().await;
        for mode in b"vvvvvvvvvviii" {
            let mut other = f.server(*mode).await;
            let closed = timeout(Duration::from_secs(3), reply(&mut other)).await;
            assert_eq!(closed.expect("prompt refusal").0, ToServer::Closed);
        }
        let mut client = daemon(f).await;
        client.send(ToHost::Ack { seq: 2 }, vec![]).expect("ack");
        for why in [AskerRefusal::Version, AskerRefusal::Input] {
            state(&mut client, AskerState::Refused { why }).await;
        }
        client.send(ToHost::Ack { seq: 4 }, vec![]).expect("ack");
        call(&mut server, 1).await;
        asked(&mut client, 1).await;
    })
    .await;
}
