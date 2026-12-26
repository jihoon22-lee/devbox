use super::caller::{Ours, prove, started};
use crate::{ask_wire::InputKind, delegate::ServerParent, wire::AskerRefusal};
use std::{cell::Cell, fs, os::unix::fs::symlink, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, net::UnixListener, process::Command, time::timeout};

// The process tree and all the descriptors are real. Only the socket peer
// is reported by the server, as it is in Hello.
const FIXTURE: &str = r#"
import os, socket, struct, subprocess, sys
shape = sys.argv[1]
if shape == 'server':
    peer = 0
    if sys.argv[2] in ('child', 'socket', 'self'):
        if sys.argv[2] == 'self':
            a, b = socket.socketpair()
            os.dup2(a.fileno(), 0)
        sock = socket.socket(fileno=0)
        peer, _, _ = struct.unpack('3i', sock.getsockopt(
            socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
    with socket.socket(socket.AF_UNIX) as s:
        s.connect('ask')
        s.sendall(struct.pack('I', peer))
        s.recv(1)
elif shape == 'child' and len(sys.argv) == 2:
    subprocess.run([sys.executable, 'fixture.py', 'child', 'serve'],
                   stdin=subprocess.DEVNULL, check=True)
else:
    source = subprocess.PIPE
    if shape in ('socket', 'child'):
        a, source = socket.socketpair()
    if shape == 'no-writer':
        source, writer = os.pipe()
        os.close(writer)
    if shape == 'file':
        source = open('fixture.py', 'rb')
    with subprocess.Popen(['./updated', 'fixture.py', 'server', shape], stdin=source) as server:
        assert server.wait() == 0
"#;

thread_local! {
    static PARENT: Cell<(u32, bool)> = const { Cell::new((0, false)) };
}

fn reused(pid: u32) -> Option<u64> {
    let time = started(pid)?;
    let (parent, seen) = PARENT.get();
    if parent == pid {
        PARENT.set((pid, true));
        return Some(time + u64::from(seen));
    }
    Some(time)
}

async fn check(shape: &str, parent: ServerParent, reuse: bool) -> Result<(), AskerRefusal> {
    let folder = tempfile::tempdir().expect("fixture");
    let here = folder.path();
    fs::write(here.join("fixture.py"), FIXTURE).expect("script");
    symlink("/usr/bin/python3", here.join("updated")).expect("server");
    let program = here.join("devbox");
    symlink("/bin/true", &program).expect("old link");
    let listener = UnixListener::bind(here.join("ask")).expect("listen");
    let mut tool = Command::new("/usr/bin/python3")
        .args(["fixture.py", shape])
        .current_dir(here)
        .stdin(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("tool");
    let stat = rustix::fs::fstat(tool.stdin.as_ref().expect("pipe")).expect("stat");
    let (mut server, _) = timeout(Duration::from_secs(20), listener.accept())
        .await
        .expect("server started")
        .expect("accept");
    let peer = server.read_u32_le().await.expect("peer");
    let input = match shape {
        "file" => InputKind::Other,
        _ if peer > 0 => InputKind::Socket { peer },
        _ => InputKind::Pipe,
    };
    let peer = server.peer_cred().expect("cred");
    let mut ours = Ours {
        stdin: (stat.st_dev, stat.st_ino),
        program: program.clone(),
        parent,
        started,
    };
    assert_eq!(prove(&peer, &input, &ours), Err(AskerRefusal::Program));
    symlink("updated", here.join("new")).expect("new link");
    fs::rename(here.join("new"), program).expect("update");
    let mut failed_reads = None;
    if shape == "pipe" && !reuse {
        let without = |missing: &std::path::Path| {
            super::caller::prove_with(&peer, &input, &ours, |path| {
                if path == missing {
                    None
                } else {
                    super::caller::identity(path)
                }
            })
        };
        let program = without(std::path::Path::new("/proc/self/exe"));
        let descriptor = without(std::path::Path::new(&format!(
            "/proc/{}/fd/1",
            tool.id().expect("tool")
        )));
        failed_reads = Some((program, descriptor));
        // A different chat or generation owns another pipe.
        let (other, _) = std::io::pipe().expect("another pipe");
        let other = rustix::fs::fstat(other).expect("stat");
        ours.stdin = (other.st_dev, other.st_ino);
        assert_eq!(prove(&peer, &input, &ours), Err(AskerRefusal::Parent));
        ours.stdin = (stat.st_dev, stat.st_ino);
        ours.started = |_| None;
        assert_eq!(prove(&peer, &input, &ours), Err(AskerRefusal::Parent));
        ours.started = started;
    }
    if reuse {
        PARENT.set((tool.id().expect("parent"), false));
        ours.started = reused;
    }
    let result = prove(&peer, &input, &ours);
    drop(server);
    assert!(tool.wait().await.expect("reap").success());
    if let Some(failures) = failed_reads {
        assert_eq!(
            failures,
            (Err(AskerRefusal::Program), Err(AskerRefusal::Input))
        );
    }
    result
}

#[tokio::test]
async fn a_pipe_or_socket_from_the_tool_and_an_updated_server() {
    for shape in ["pipe", "socket"] {
        assert_eq!(check(shape, ServerParent::Tool, false).await, Ok(()));
    }
}

#[tokio::test]
async fn only_the_named_tool_may_use_its_own_child() {
    assert_eq!(
        check("child", ServerParent::ToolsChild, false).await,
        Ok(())
    );
    assert_eq!(
        check("child", ServerParent::Tool, false).await,
        Err(AskerRefusal::Parent)
    );
}

#[tokio::test]
async fn input_must_come_from_the_parent() {
    for shape in ["no-writer", "file", "self"] {
        assert_eq!(
            check(shape, ServerParent::Tool, false).await,
            Err(AskerRefusal::Input),
            "{shape}"
        );
    }
}

#[tokio::test]
async fn a_reused_number_is_not_the_same_process() {
    assert_eq!(
        check("pipe", ServerParent::Tool, true).await,
        Err(AskerRefusal::Parent)
    );
}

#[test]
fn separate_host() {
    if std::env::var_os("TEST_FOREIGN_TOOL_PIPE").is_none() {
        return;
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let listener = UnixListener::bind("ask").expect("foreign listener");
        println!("ready");
        let (mut server, _) = listener.accept().await.expect("connection");
        assert_eq!(server.read_u32_le().await.expect("pipe"), 0);
        let peer = server.peer_cred().expect("cred");
        let stat = rustix::fs::fstat(std::io::stdin()).expect("shared pipe");
        let stdin = (stat.st_dev, stat.st_ino);
        let ours = Ours {
            stdin,
            program: "/usr/bin/python3".into(),
            parent: ServerParent::Tool,
            started,
        };
        assert_eq!(
            prove(&peer, &InputKind::Pipe, &ours),
            Err(AskerRefusal::Parent)
        );
    });
}

#[tokio::test]
async fn the_right_pipe_in_another_hosts_tree_is_refused() {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let folder = tempfile::tempdir().expect("fixture");
    let here = folder.path();
    fs::write(here.join("fixture.py"), FIXTURE).expect("script");
    symlink("/usr/bin/python3", here.join("updated")).expect("server");
    let (input, writer) = std::io::pipe().expect("tool pipe");
    let mut host = Command::new(std::env::current_exe().expect("exe"))
        .args([
            "--exact",
            "host::caller_tests::separate_host",
            "--nocapture",
        ])
        .env("TEST_FOREIGN_TOOL_PIPE", "1")
        .stdin(writer)
        .current_dir(here)
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .expect("other host");
    let mut lines = BufReader::new(host.stdout.take().expect("stdout")).lines();
    let limit = Duration::from_secs(20);
    let ready = timeout(limit, async {
        while let Ok(Some(line)) = lines.next_line().await {
            if line.ends_with("ready") {
                return true;
            }
        }
        false
    })
    .await;
    if !matches!(ready, Ok(true)) {
        let _ = host.kill().await;
        panic!("other host did not become ready");
    }
    let tool = Command::new("/usr/bin/python3")
        .args(["fixture.py", "pipe"])
        .current_dir(here)
        .stdin(input)
        .kill_on_drop(true)
        .spawn();
    let Ok(mut tool) = tool else {
        let _ = host.kill().await;
        panic!("could not start tool");
    };
    let done = timeout(limit, async { tokio::try_join!(tool.wait(), host.wait()) }).await;
    let Ok(Ok((tool_status, host_status))) = done else {
        let _ = host.kill().await;
        let _ = tool.kill().await;
        panic!("fixture did not finish");
    };
    assert!(tool_status.success() && host_status.success());
}
