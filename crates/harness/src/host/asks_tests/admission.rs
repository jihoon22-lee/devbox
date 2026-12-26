use super::*;

#[tokio::test]
async fn codex_admits_only_one_server_per_generation() {
    for number in 1..=2 {
        generation(
            Buffer::default(),
            number,
            false,
            (ServerParent::Tool, TOOL),
            async |f| {
                let first = f.welcome().await;
                let mut client = daemon(f).await;
                if number == 1 {
                    let mut waiting = f.server(b'p').await;
                    drop(first);
                    assert_eq!(reply(&mut waiting).await.0, ToServer::Closed);
                } else {
                    drop(first);
                }
                state(&mut client, AskerState::Left).await;
                let mut late = f.server(b'p').await;
                assert_eq!(reply(&mut late).await.0, ToServer::Closed);
            },
        )
        .await;
    }
}

// codex-sub-5:87 starts a second server from the same tool, with its own pipe.
#[tokio::test]
async fn an_inner_agent_has_no_tools() {
    generation(
        Buffer::default(),
        1,
        false,
        (ServerParent::Tool, TOOL),
        async |f| {
            let mut parent = f.welcome().await;
            let mut client = daemon(f).await;
            let mut inner = f.server(b'p').await;
            assert_eq!(reply(&mut inner).await, (ToServer::Closed, vec![]));
            call(&mut parent, 1).await;
            asked(&mut client, 1).await;
            answer(&client, "1", "parent");
            assert_eq!(reply(&mut parent).await.1, b"parent");
        },
    )
    .await;
}

// OpenCode starts serve (same program), which either starts the server itself or
// starts another program to run the shell command.
const ACP: &str = r#"
import os, socket, subprocess, sys
with socket.socket(socket.AF_UNIX) as control:
    control.connect('launch')
    mode = control.recv(1)
    serve = '''
import os, subprocess, sys
argv = [os.environ['SERVER'], '--exact', 'host::asks_tests::server']
if sys.argv[1] == 'x':
    argv = ['/bin/sh', '-c', '"$@"; exit $?', 'opencode-pty', *argv]
with subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as server:
    assert server.wait() == 0
'''
    subprocess.run([sys.executable, '-c', serve, mode.decode()], stdin=subprocess.DEVNULL,
                   env=dict(os.environ, ASK_TEST='p'), check=True)
"#;

#[tokio::test]
async fn the_grandchild_is_proven() {
    generation(
        Buffer::default(),
        1,
        true,
        (ServerParent::ToolsChild, ACP),
        async |f| {
            let mut server = f.welcome().await;
            let mut client = daemon(f).await;
            call(&mut server, 1).await;
            asked(&mut client, 1).await;
            answer(&client, "1", "ok");
            assert_eq!(reply(&mut server).await.1, b"ok");
        },
    )
    .await;
}

#[tokio::test]
async fn another_program_below_it_is_not() {
    generation(
        Buffer::default(),
        1,
        true,
        (ServerParent::ToolsChild, ACP),
        async |f| {
            let mut server = f.server(b'x').await;
            assert_eq!(reply(&mut server).await.0, ToServer::Closed);
            let mut client = f.attach(0).await;
            assert!(matches!(
                next(&mut client).await.entry,
                Entry::Started { .. }
            ));
            state(
                &mut client,
                AskerState::Refused {
                    why: AskerRefusal::Parent,
                },
            )
            .await;
        },
    )
    .await;
}

pub(super) fn prepare(folder: &std::path::Path, script: &str) {
    if script == AGY {
        let worker = include_bytes!("../../../fixtures/asker.py");
        fs::write(folder.join("asker.py"), worker).expect("worker");
    }
}

// A second front and its worker are the same executable as the real front.
// Only the real front holds the host pipe. Use the fake's actual pipe relay.
const AGY: &str = r#"
import os, socket, subprocess, sys
with socket.socket(socket.AF_UNIX) as control:
    control.connect('launch')
    mode = control.recv(1)
    worker = [sys.executable, 'asker.py', 'worker']
    argv = [os.environ['SERVER'], '--exact', 'host::asks_tests::server']
    if mode == b'f':
        argv = [*worker, *worker, *argv]
    if mode in (b's', b'f'):
        argv = ['/bin/sh', '-c', '"$@"; exit $?', 'shell', *argv]
    with subprocess.Popen([*worker, *argv], env=dict(os.environ, ASK_TEST='p'),
                          stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as child:
        assert not control.recv(1)
        child.stdin.close()
        assert child.wait() == 0
"#;

async fn antigravity(test: impl AsyncFnOnce(&mut Fixture)) {
    let crate::delegate::DelegateWay::Server { parent, again } =
        crate::adapter::antigravity::DELEGATION
    else {
        panic!("server route")
    };
    generation(Buffer::default(), 1, again, (parent, AGY), test).await;
}

#[tokio::test]
async fn antigravity_admits_its_workers_server() {
    antigravity(async |f| {
        let mut server = f.welcome().await;
        let mut client = daemon(f).await;
        call(&mut server, 1).await;
        asked(&mut client, 1).await;
        answer(&client, "1", "ok");
        assert_eq!(reply(&mut server).await.1, b"ok");
    })
    .await;
}

async fn refused_below_worker(mode: u8) {
    antigravity(async |f| {
        let mut server = f.server(mode).await;
        assert_eq!(reply(&mut server).await.0, ToServer::Closed);
        let mut client = f.attach(0).await;
        assert!(matches!(
            next(&mut client).await.entry,
            Entry::Started { .. }
        ));
        state(
            &mut client,
            AskerState::Refused {
                why: AskerRefusal::Parent,
            },
        )
        .await;
    })
    .await;
}

#[tokio::test]
async fn antigravity_refuses_a_server_below_the_workers_shell() {
    refused_below_worker(b's').await;
}

#[tokio::test]
async fn antigravity_refuses_a_second_front_from_the_workers_shell() {
    refused_below_worker(b'f').await;
}
