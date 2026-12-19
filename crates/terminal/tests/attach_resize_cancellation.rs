mod support;
use devbox_protocol::{
    Ctx, Done, Fail,
    frame::Frame,
    stream::{Credit, StreamEnds, StreamError, StreamOpener, StreamSink, StreamTx},
};
use devbox_terminal::*;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
struct Sink(Option<mpsc::Sender<Frame>>);
impl StreamSink for Sink {
    fn push(
        &self,
        frame: Frame,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + '_>> {
        Box::pin(async move {
            match &self.0 {
                Some(tx) => tx.send(frame).await.is_ok(),
                None => true,
            }
        })
    }
}
struct Opener {
    id: u32,
    ends: Mutex<Option<StreamEnds>>,
    opened: Arc<AtomicBool>,
}
impl StreamOpener for Opener {
    fn owns(&self, id: u32) -> bool {
        id == self.id
    }
    fn open(&self) -> Result<StreamEnds, StreamError> {
        self.opened.store(true, Ordering::SeqCst);
        self.ends
            .lock()
            .expect("opener")
            .take()
            .ok_or(StreamError::Closed)
    }
}
fn context(id: u32, closed: CancellationToken, opened: Arc<AtomicBool>) -> Ctx {
    context_with_output(id, closed, opened, None)
}
fn context_with_output(
    id: u32,
    closed: CancellationToken,
    opened: Arc<AtomicBool>,
    output: Option<mpsc::Sender<Frame>>,
) -> Ctx {
    let (_input, input) = mpsc::channel(4);
    Ctx {
        channel: 0,
        cancel: CancellationToken::new(),
        streams: Some(Arc::new(Opener {
            id,
            opened,
            ends: Mutex::new(Some(StreamEnds {
                id,
                tx: StreamTx::new(
                    id,
                    0,
                    Arc::new(Credit::new(0)),
                    Arc::new(Sink(output)),
                    closed,
                ),
                input,
            })),
        })),
    }
}
async fn until(mut condition: impl AsyncFnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !condition().await {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("fixture deadline");
}
struct Resume {
    pid: i32,
    stopped: bool,
}
impl Resume {
    fn stop(pid: i32) -> Self {
        // This PID is obtained from the unique fixture server's owned client.
        assert!(
            std::process::Command::new("kill")
                .args(["-STOP", &pid.to_string()])
                .status()
                .expect("signal owned client")
                .success(),
            "stop owned attachment client"
        );
        Self { pid, stopped: true }
    }
    fn resume(&mut self) {
        assert!(
            std::process::Command::new("kill")
                .args(["-CONT", &self.pid.to_string()])
                .status()
                .expect("signal owned client")
                .success(),
            "resume owned attachment client"
        );
        self.stopped = false;
    }
}
impl Drop for Resume {
    fn drop(&mut self) {
        if self.stopped {
            let _ = std::process::Command::new("kill")
                .args(["-CONT", &self.pid.to_string()])
                .status();
        }
    }
}
async fn zero_credit_owner(
    h: &support::Harness,
    closed: CancellationToken,
    output: Option<mpsc::Sender<Frame>>,
) -> TerminalSession {
    let session = h
        .terminal
        .create(CreateSession {
            project_id: None,
            cwd: Some(h.home.path().display().to_string()),
            title: None,
            command: Some(
                "for i in $(seq 1 300); do printf 'row-%05d\\n' $i; done; exec sleep 60".into(),
            ),
            attach_zellij: None,
        })
        .await
        .expect("create");
    until(async || {
        h.terminal
            .tmux()
            .capture_tail(&session.id, 1)
            .await
            .expect("seeded screen")
            .contains("row-00300")
    })
    .await;
    h.terminal
        .attach(
            context_with_output(1, closed, Arc::new(AtomicBool::new(false)), output),
            AttachSession {
                id: session.id.clone(),
                cols: 100,
                rows: 10,
                read_only: false,
            },
        )
        .await
        .expect("zero-credit owner");
    session
}

async fn resize(
    h: &support::Harness,
    owner: u32,
    stream_id: u32,
) -> Result<Done, Fail<TerminalError>> {
    h.terminal
        .resize(
            context(owner, CancellationToken::new(), Arc::default()),
            ResizeStream {
                stream_id,
                cols: 100,
                rows: 30,
            },
        )
        .await
}

async fn owner_pid(h: &support::Harness, session: &TerminalSession) -> i32 {
    let clients = h
        .terminal
        .tmux()
        .run(&[
            "list-clients",
            "-t",
            &session.id,
            "-F",
            "#{client_pid} #{client_height}",
        ])
        .await
        .expect("owned client");
    clients
        .lines()
        .find(|line| line.split_whitespace().count() == 2)
        .expect("owned ordinary client")
        .split_whitespace()
        .next()
        .expect("pid")
        .parse()
        .expect("numeric pid")
}

async fn wait_for_resize(pid: i32) {
    until(async || {
        let output = std::process::Command::new("stty")
            .args(["-F", &format!("/proc/{pid}/fd/0"), "size"])
            .output()
            .expect("read owned tty size");
        output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == "30 100"
    })
    .await;
}

#[tokio::test]
async fn cancelled_issued_resize_keeps_session_gate_until_client_ack() {
    let h = Arc::new(support::Harness::new());
    let owner_closed = CancellationToken::new();
    let session = zero_credit_owner(&h, owner_closed.clone(), None).await;
    let pid = owner_pid(&h, &session).await;
    let mut resume = Resume::stop(pid);
    let resized = h.clone();
    let request = tokio::spawn(async move { resize(&resized, 1, 1).await });
    wait_for_resize(pid).await;
    assert!(
        !request.is_finished(),
        "resize must await stopped client's acknowledgement"
    );
    request.abort();
    assert!(request.await.expect_err("cancelled caller").is_cancelled());
    let reader_closed = CancellationToken::new();
    let opened = Arc::new(AtomicBool::new(false));
    let ctx = context(2, reader_closed.clone(), opened.clone());
    let attached = h.clone();
    let target = session.id.clone();
    let reader = tokio::spawn(async move {
        attached
            .terminal
            .attach(
                ctx,
                AttachSession {
                    id: target,
                    cols: 5,
                    rows: 5,
                    read_only: true,
                },
            )
            .await
    });
    until(async || opened.load(Ordering::SeqCst)).await;
    assert!(
        !reader.is_finished(),
        "cancelled resize must retain only its own session gate"
    );
    let other = h
        .terminal
        .create(CreateSession {
            project_id: None,
            cwd: Some(h.home.path().display().to_string()),
            title: None,
            command: Some("exec sleep 60".into()),
            attach_zellij: None,
        })
        .await
        .expect("other session");
    let other_closed = CancellationToken::new();
    tokio::time::timeout(
        Duration::from_secs(2),
        h.terminal.attach(
            context(3, other_closed.clone(), Arc::new(AtomicBool::new(false))),
            AttachSession {
                id: other.id,
                cols: 5,
                rows: 5,
                read_only: true,
            },
        ),
    )
    .await
    .expect("other session independent")
    .expect("other attach");
    other_closed.cancel();
    resume.resume();
    let reader = tokio::time::timeout(Duration::from_secs(5), reader)
        .await
        .expect("ack releases same-session gate")
        .expect("reader task")
        .expect("reader attach");
    assert_eq!(
        (reader.cols, reader.rows),
        (100, 30),
        "readonly dimensions follow acknowledged resize"
    );
    owner_closed.cancel();
    reader_closed.cancel();
    until(async || {
        h.terminal
            .tmux()
            .run(&["list-clients", "-t", &session.id])
            .await
            .expect("client cleanup")
            .is_empty()
    })
    .await;
}

#[tokio::test]
async fn cancelled_grid_preparation_restores_owner_before_next_readonly_boundary() {
    let h = Arc::new(support::Harness::new());
    let session = h
        .terminal
        .create(CreateSession {
            project_id: None,
            cwd: Some(h.home.path().display().to_string()),
            title: None,
            command: Some("exec sleep 60".into()),
            attach_zellij: None,
        })
        .await
        .expect("create");
    let owner_closed = CancellationToken::new();
    h.terminal
        .attach(
            context(1, owner_closed.clone(), Arc::new(AtomicBool::new(false))),
            AttachSession {
                id: session.id.clone(),
                cols: 100,
                rows: 30,
                read_only: false,
            },
        )
        .await
        .expect("owner");
    h.terminal
        .tmux()
        .run(&[
            "set-hook",
            "-t",
            &session.id,
            "after-refresh-client",
            "wait-for fixture-owned-prep",
        ])
        .await
        .expect("owned preparation gate");
    let preparing = h.clone();
    let target = session.id.clone();
    let pending_closed = CancellationToken::new();
    let ctx = context(2, pending_closed.clone(), Arc::new(AtomicBool::new(false)));
    let request = tokio::spawn(async move {
        preparing
            .terminal
            .attach(
                ctx,
                AttachSession {
                    id: target,
                    cols: 100,
                    rows: 10,
                    read_only: false,
                },
            )
            .await
    });
    until(async || {
        h.terminal
            .tmux()
            .run(&["list-panes", "-t", &session.id, "-F", "#{pane_height}"])
            .await
            .expect("prepared smaller grid")
            .trim()
            == "10"
    })
    .await;
    request.abort();
    assert!(
        request
            .await
            .expect_err("aborted preparing caller")
            .is_cancelled()
    );
    assert!(pending_closed.is_cancelled());
    let reader_closed = CancellationToken::new();
    let reader = tokio::time::timeout(
        Duration::from_secs(5),
        h.terminal.attach(
            context(3, reader_closed.clone(), Arc::new(AtomicBool::new(false))),
            AttachSession {
                id: session.id.clone(),
                cols: 5,
                rows: 5,
                read_only: true,
            },
        ),
    )
    .await
    .expect("owned cleanup releases next boundary")
    .expect("readonly attach");
    assert_eq!(
        (reader.cols, reader.rows),
        (100, 30),
        "temporary helper must be removed before next readonly grid query"
    );
    assert_eq!(
        h.terminal
            .tmux()
            .run(&["list-panes", "-t", &session.id, "-F", "#{pane_height}"])
            .await
            .expect("restored grid")
            .trim(),
        "30"
    );
    owner_closed.cancel();
    reader_closed.cancel();
    until(async || {
        h.terminal
            .tmux()
            .run(&["list-clients", "-t", &session.id])
            .await
            .expect("cleanup")
            .is_empty()
    })
    .await;
}
#[tokio::test]
async fn normal_close_during_issued_resize_hands_cleanup_to_ack_owner() {
    let h = Arc::new(support::Harness::new());
    let owner_closed = CancellationToken::new();
    let (tx, mut output) = mpsc::channel(1);
    let session = zero_credit_owner(&h, owner_closed.clone(), Some(tx)).await;
    let pid = owner_pid(&h, &session).await;
    let mut resume = Resume::stop(pid);
    let resized = h.clone();
    let request = tokio::spawn(async move { resize(&resized, 1, 1).await });
    wait_for_resize(pid).await;
    owner_closed.cancel();
    tokio::time::timeout(Duration::from_secs(5), request)
        .await
        .expect("close during ACK must not deadlock")
        .expect("resize task")
        .expect_err("closed stream resize");
    until(async || {
        h.terminal
            .tmux()
            .run(&["list-clients", "-t", &session.id])
            .await
            .expect("closed peer cleanup")
            .is_empty()
    })
    .await;
    resume.stopped = false; // Reaper killed and reaped this stopped fixture PID.
    assert!(
        tokio::time::timeout(Duration::from_secs(2), output.recv())
            .await
            .expect("peer close releases output")
            .is_none(),
        "peer already closed, no FIN"
    );
    let reader_closed = CancellationToken::new();
    tokio::time::timeout(
        Duration::from_secs(2),
        h.terminal.attach(
            context(2, reader_closed.clone(), Arc::new(AtomicBool::new(false))),
            AttachSession {
                id: session.id.clone(),
                cols: 5,
                rows: 5,
                read_only: true,
            },
        ),
    )
    .await
    .expect("failed ACK releases cleanup lease")
    .expect("next reader");
    reader_closed.cancel();
    until(async || {
        h.terminal
            .tmux()
            .run(&["list-clients", "-t", &session.id])
            .await
            .expect("reader cleanup")
            .is_empty()
    })
    .await;
}

#[cfg(unix)]
#[tokio::test]
async fn failed_resize_ack_finishes_only_its_owner_without_blocking_cleanup() {
    const CHILD: &str = "DEVBOX_TEST_RESIZE_ACK_FAILURE";
    if std::env::var_os(CHILD).is_none() {
        // Fail only the ACK query in a child process. Keep the real tmux peer
        // alive until the terminal service reaps it and verifies its removal.
        let fixture = tempfile::tempdir().expect("wrapper directory");
        devbox_test_support::write_executable(
            &fixture.path().join("tmux"),
            r#"#!/bin/sh
for arg in "$@"; do
    if [ "$arg" = '#{client_pid} #{client_width} #{client_height}' ]; then
        echo fixture-resize-failure >&2
        exit 1
    fi
done
PATH="$DEVBOX_TEST_RESIZE_ACK_FAILURE" exec tmux "$@"
"#,
        );
        let original_path = std::env::var_os("PATH").expect("runner PATH");
        let path = std::env::join_paths(
            std::iter::once(fixture.path().to_path_buf())
                .chain(std::env::split_paths(&original_path)),
        )
        .expect("child-only PATH");
        let status = tokio::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "failed_resize_ack_finishes_only_its_owner_without_blocking_cleanup",
                "--nocapture",
            ])
            .env(CHILD, original_path)
            .env("PATH", path)
            .status()
            .await
            .expect("child status");
        assert!(status.success(), "isolated fixture failed");
        return;
    }
    // Time out inside the child so unwinding drops the fixture and its tmux server.
    let h = support::Harness::new();
    tokio::time::timeout(Duration::from_secs(20), check_failed_resize(&h))
        .await
        .expect("isolated fixture deadline");
}
#[cfg(unix)]
async fn check_failed_resize(h: &support::Harness) {
    use devbox_protocol::stream::{FLAG_FIN, parse_stream};
    let closed = CancellationToken::new();
    let (tx, mut frames) = mpsc::channel(1);
    let blocked = tx.clone().reserve_owned().await.expect("stall output");
    let session = zero_credit_owner(h, closed.clone(), Some(tx)).await;
    let reader = CancellationToken::new();
    let attach = |id, closed, read_only| {
        h.terminal.attach(
            context(id, closed, Arc::default()),
            AttachSession {
                id: session.id.clone(),
                cols: 80,
                rows: 24,
                read_only,
            },
        )
    };
    attach(2, reader.clone(), true)
        .await
        .expect("same-session reader");
    assert!(matches!(
        resize(h, 2, 1).await,
        Err(Fail::Domain(TerminalError::NotFound { .. }))
    ));
    resize(h, 2, 2).await.expect("read-only resize is a no-op");
    assert!(!closed.is_cancelled());
    let failure = tokio::time::timeout(Duration::from_secs(5), resize(h, 1, 1))
        .await
        .expect("stalled FIN must not block ACK cleanup")
        .expect_err("failed ACK");
    assert!(matches!(failure, Fail::Internal(reason) if reason.contains("fixture-resize-failure")));
    assert!(closed.is_cancelled());
    assert!(!reader.is_cancelled());
    let replacement = CancellationToken::new();
    tokio::time::timeout(
        Duration::from_secs(5),
        attach(3, replacement.clone(), false),
    )
    .await
    .expect("same-session gate released while FIN is stalled")
    .expect("reattach");
    drop(blocked);
    tokio::time::timeout(Duration::from_secs(2), async {
        let frame = frames.recv().await.expect("resize failure must send FIN");
        assert_eq!(parse_stream(&frame.body), Some((1, FLAG_FIN, &[][..])));
        assert!(frames.recv().await.is_none(), "exactly one FIN");
    })
    .await
    .expect("FIN after draining the sink");
    assert!(!reader.is_cancelled() && !replacement.is_cancelled());
    reader.cancel();
    replacement.cancel();
    until(async || {
        h.terminal
            .tmux()
            .run(&["list-clients", "-t", &session.id])
            .await
            .expect("owned cleanup")
            .is_empty()
    })
    .await;
}
