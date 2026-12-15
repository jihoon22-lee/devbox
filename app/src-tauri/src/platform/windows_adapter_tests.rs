use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

// Reserve both addresses inspected by the production probe. Nothing listens
// until the test explicitly promotes one of the bound sockets to a listener.
fn loopback_pair() -> (u16, tokio::net::TcpSocket, tokio::net::TcpSocket) {
    use std::net::{Ipv4Addr, Ipv6Addr};
    use tokio::net::TcpSocket;

    // An ephemeral IPv4 port can already belong to an unrelated IPv6 socket.
    // Allocate the pair before making any probe or assertion.
    for _ in 0..16 {
        let v4 = TcpSocket::new_v4().expect("owned IPv4 socket");
        v4.bind((Ipv4Addr::LOCALHOST, 0).into())
            .expect("bind owned IPv4 port");
        let port = v4.local_addr().expect("owned address").port();
        let v6 = TcpSocket::new_v6().expect("owned IPv6 socket");
        match v6.bind((Ipv6Addr::LOCALHOST, port).into()) {
            Ok(()) => return (port, v4, v6),
            Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => continue,
            Err(error) => panic!("bind owned IPv6 port: {error}"),
        }
    }
    panic!("no shared loopback port available");
}

fn assert_loopback_reserved(port: u16) {
    let v4 = tokio::net::TcpSocket::new_v4().expect("owned IPv4 socket");
    let v6 = tokio::net::TcpSocket::new_v6().expect("owned IPv6 socket");
    assert!(
        v4.bind((std::net::Ipv4Addr::LOCALHOST, port).into())
            .is_err(),
        "IPv4 port released before probe"
    );
    assert!(
        v6.bind((std::net::Ipv6Addr::LOCALHOST, port).into())
            .is_err(),
        "IPv6 port was not reserved"
    );
}

#[tokio::test]
async fn windows_native_probe_accepts_ipv6_only_loopback() {
    let (port, _v4, v6) = loopback_pair();
    let _listener = v6.listen(1).expect("listen on IPv6 only");
    assert!(loopback_port_open(port).await);
}

#[tokio::test]
async fn windows_native_probe_accepts_ipv4_and_rejects_closed_loopback() {
    let (port, v4, _v6) = loopback_pair();
    assert_loopback_reserved(port);
    assert!(!loopback_port_open(port).await);
    let _listener = v4.listen(1).expect("listen on IPv4 only");
    assert!(loopback_port_open(port).await);
}

struct HeldReader(Arc<AtomicBool>);
impl Drop for HeldReader {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

struct AbortTask<T>(tokio::task::JoinHandle<T>);
impl<T> Drop for AbortTask<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[tokio::test]
async fn windows_native_heartbeat_has_cadence_and_stops_with_direct_child() {
    let (output, mut events) = tokio::sync::mpsc::channel(16);
    let done = CancellationToken::new();
    let token = done.clone();
    let start = tokio::time::Instant::now();
    let mut task = AbortTask(tokio::spawn(async move {
        heartbeat(
            &output,
            &RunIdentity {
                run_id: "quiet".into(),
                attempt_id: "attempt".into(),
            },
            &token,
            Duration::from_millis(20),
        )
        .await
    }));
    for _ in 0..2 {
        let event = tokio::time::timeout(Duration::from_secs(1), events.recv())
            .await
            .expect("fixture result")
            .expect("fixture value");
        assert_eq!(event.run_id, "quiet");
        assert_eq!(event.attempt_id, "attempt");
        assert!(matches!(event.event, WindowsOutput::Heartbeat));
    }
    assert!(start.elapsed() >= Duration::from_millis(40));
    done.cancel();
    tokio::time::timeout(Duration::from_secs(1), &mut task.0)
        .await
        .expect("fixture result")
        .expect("fixture result")
        .expect("fixture result");
    assert!(events.recv().await.is_none());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn windows_native_quiet_fixture_heartbeat_allows_cancelling_owned_process() {
    let fixture = tempfile::tempdir().expect("fixture result");
    let executable = fixture.path().join("quiet.py");
    devbox_test_support::write_executable(
        &executable,
        "#!/usr/bin/python3\nimport os,time\nfrom pathlib import Path\nPath(__file__).with_suffix('.pid').write_text(str(os.getpid()))\ntime.sleep(60)\n",
    );
    let pid_file = executable.with_extension("pid");
    let (output, mut events) = tokio::sync::mpsc::channel(16);
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let mut task = AbortTask(tokio::spawn(async move {
        run_with_executable(
            RunWindows {
                run_id: "quiet".into(),
                attempt_id: "attempt".into(),
                cwd: "C:\\fixture".into(),
                command: "fixture".into(),
                env: Default::default(),
                ports: vec![18432],
                observation: devbox_protocol::windows::ObservationControl {
                    schema: 1,
                    launch_id: "owned-launch".into(),
                    nonce: "0123456789abcdef0123456789abcdef".into(),
                    job_name: "Local\\Devbox.Observe.0123456789abcdef0123456789abcdef".into(),
                    assigned_path: "C:\\owned\\control\\assigned.json".into(),
                    grant_path: "C:\\owned\\control\\grant.json".into(),
                    closed_path: "C:\\owned\\control\\closed.json".into(),
                    holder_ready_path: Some("C:\\owned\\control\\holder-ready".into()),
                    emptied_path: Some("C:\\owned\\control\\emptied.json".into()),
                },
            },
            output,
            token,
            executable.as_os_str(),
        )
        .await;
    }));
    let event = tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("quiet process must send a heartbeat")
        .expect("fixture value");
    assert!(matches!(event.event, WindowsOutput::Heartbeat));
    let pid: u32 = std::fs::read_to_string(&pid_file)
        .expect("fixture result")
        .parse()
        .expect("fixture result");
    let process = std::path::PathBuf::from(format!("/proc/{pid}"));
    assert!(process.exists());
    cancel.cancel();
    tokio::time::timeout(Duration::from_secs(3), &mut task.0)
        .await
        .expect("cancel must stop the direct fixture process")
        .expect("fixture result");
    assert!(!process.exists(), "owned direct child must be reaped");
    while let Some(event) = events.recv().await {
        assert!(matches!(event.event, WindowsOutput::Heartbeat));
    }
}

#[tokio::test]
async fn windows_native_exit_code_survives_descendant_pipe_drain_deadline() {
    let dropped = Arc::new(AtomicBool::new(false));
    let reader = HeldReader(dropped.clone());
    let start = tokio::time::Instant::now();
    let result = tokio::time::timeout(
        Duration::from_secs(1),
        child_and_output(
            async { Ok(42) },
            async {
                let _reader = reader;
                std::future::pending::<Result<(), ()>>().await
            },
            Duration::from_millis(20),
        ),
    )
    .await
    .expect("direct child completion must not wait forever for descendants");
    assert_eq!(result, Ok(42));
    assert!(start.elapsed() >= Duration::from_millis(20));
    assert!(dropped.load(Ordering::SeqCst));
}

#[tokio::test]
async fn windows_native_output_eof_still_waits_for_direct_child_status() {
    let result = child_and_output(
        async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            Ok(17)
        },
        async { Ok(()) },
        Duration::from_millis(5),
    )
    .await;
    assert_eq!(result, Ok(17));
}

#[tokio::test]
async fn windows_native_output_error_fails_without_waiting_for_child_exit() {
    let result = tokio::time::timeout(
        Duration::from_secs(1),
        child_and_output(
            std::future::pending::<Result<i32, ()>>(),
            async { Err(()) },
            Duration::from_millis(20),
        ),
    )
    .await
    .expect("read failure must be returned immediately");
    assert_eq!(result, Err(()));
}

#[tokio::test]
async fn windows_native_stdin_timeout_fails_and_closes_owned_pipe() {
    let (writer, mut reader) = tokio::io::duplex(1);
    let result = tokio::time::timeout(
        Duration::from_secs(1),
        write_stdin(writer, b"ab", Duration::from_millis(20)),
    )
    .await
    .expect("unresponsive stdin must time out");
    assert_eq!(result, Err(()));
    let mut bytes = Vec::new();
    tokio::time::timeout(Duration::from_secs(1), reader.read_to_end(&mut bytes))
        .await
        .expect("timed-out writer must be dropped")
        .expect("fixture result");
    assert_eq!(bytes, b"a");
}

#[tokio::test]
async fn windows_native_readiness_checks_every_port_at_cadence_and_emits_once() {
    let count = Arc::new(AtomicUsize::new(0));
    let visits = count.clone();
    let (output, mut events) = tokio::sync::mpsc::channel(16);
    let identity = RunIdentity {
        run_id: "r".into(),
        attempt_id: "a".into(),
    };
    let start = tokio::time::Instant::now();
    readiness(
        &[18432, 18433],
        &output,
        &identity,
        &CancellationToken::new(),
        Duration::from_millis(20),
        move |port| {
            let index = visits.fetch_add(1, Ordering::SeqCst);
            async move {
                assert_eq!(
                    port,
                    if index.is_multiple_of(2) {
                        18432
                    } else {
                        18433
                    }
                );
                index != 1
            }
        },
    )
    .await
    .expect("fixture result");
    assert!(start.elapsed() >= Duration::from_millis(20));
    assert_eq!(count.load(Ordering::SeqCst), 4);
    let ready = events.try_recv().expect("fixture result");
    assert_eq!(ready.run_id, "r");
    assert_eq!(ready.attempt_id, "a");
    assert!(matches!(ready.event, WindowsOutput::Ready));
    assert!(events.try_recv().is_err());
}

#[tokio::test]
async fn windows_native_readiness_stops_when_process_exits_without_emitting_ready() {
    let (output, mut events) = tokio::sync::mpsc::channel(16);
    let identity = RunIdentity {
        run_id: "r".into(),
        attempt_id: "a".into(),
    };
    let done = CancellationToken::new();
    done.cancel();
    readiness(
        &[18432],
        &output,
        &identity,
        &done,
        Duration::from_millis(20),
        |_| async { panic!("exited process must not probe") },
    )
    .await
    .expect("fixture result");
    assert!(events.try_recv().is_err());
}

#[test]
fn windows_runs_start_powershell_without_a_console_window() {
    // The GUI app has no console, so each run would get a visible one for its whole life. The
    // bootstrap uses only its pipes, so it sets CREATE_NO_WINDOW as windows_probe.rs, external.rs
    // and wsl.rs do. The flag is Windows-only code: the MSVC check compiles it, and this pins it.
    let source = include_str!("windows.rs");
    assert_eq!(source.matches("Command::new(executable)").count(), 1);
    let start = source
        .find("Command::new(executable)")
        .expect("the run's spawn");
    let end = start + source[start..].find(".spawn()").expect("the run's spawn");
    assert!(source[start..end].contains(".creation_flags(0x0800_0000)"));
}
