use super::*;

#[tokio::test]
async fn codex_admits_only_one_server_per_generation() {
    for number in 1..=2 {
        generation(
            Buffer::default(),
            number,
            false,
            ServerParent::Tool,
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
    generation(Buffer::default(), 1, false, ServerParent::Tool, async |f| {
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

// OpenCode starts serve (same program), which either starts the server itself or
// starts another program to run the shell command.
pub(super) fn script(parent: ServerParent) -> &'static str {
    match parent {
        ServerParent::ToolsChild => ACP,
        ServerParent::Tool => TOOL,
    }
}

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
        ServerParent::ToolsChild,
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
        ServerParent::ToolsChild,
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
