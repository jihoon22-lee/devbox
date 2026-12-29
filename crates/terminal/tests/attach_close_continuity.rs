mod support;
use devbox_protocol::{
    Ctx,
    frame::Frame,
    stream::{Credit, StreamEnds, StreamError, StreamOpener, StreamSink, StreamTx, parse_stream},
};
use devbox_terminal::*;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;
#[derive(Default)]
struct Output(Mutex<Vec<u8>>);
impl StreamSink for Output {
    fn push(
        &self,
        frame: Frame,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + '_>> {
        Box::pin(async move {
            self.0
                .lock()
                .expect("output")
                .extend_from_slice(parse_stream(&frame.body).expect("frame").2);
            true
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
        id == self.id && self.opened.load(Ordering::SeqCst)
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
fn context(
    id: u32,
    output: Arc<Output>,
    closed: CancellationToken,
    opened: Arc<AtomicBool>,
) -> Ctx {
    let (_input, input) = tokio::sync::mpsc::channel(4);
    Ctx {
        channel: 0,
        cancel: CancellationToken::new(),
        streams: Some(Arc::new(Opener {
            id,
            opened,
            ends: Mutex::new(Some(StreamEnds {
                id,
                tx: StreamTx::new(id, 0, Arc::new(Credit::new(256 * 1024)), output, closed),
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
async fn seeded(h: &support::Harness) -> String {
    let session = h
        .terminal
        .create(CreateSession {
            project_id: None,
            cwd: Some(h.home.path().display().to_string()),
            title: None,
            command: Some(
                "for i in $(seq 1 300); do printf 'number-%05d\\n' $i; done; exec sleep 60".into(),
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
            .expect("screen")
            .contains("number-00300")
    })
    .await;
    session.id
}
fn all_rows(output: &Output) {
    let bytes = output.0.lock().expect("output").clone();
    let text = String::from_utf8_lossy(&bytes);
    let (history, live) = text.split_once('\u{1b}').expect("history then redraw");
    for i in 1..=300 {
        let row = format!("number-{i:05}");
        assert_eq!(
            history.match_indices(&row).count() + usize::from(live.contains(&row)),
            1,
            "{row} missing/duplicated across history/initial screen"
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn attaching_to_a_stale_row_does_not_restart_the_server() {
    let h = support::Harness::new();
    let id = seeded(&h).await;
    let tmux = h.terminal.tmux();
    let path = tmux
        .run(&["display-message", "-p", "#{socket_path}"])
        .await
        .expect("fixture socket");
    let socket = std::path::Path::new(path.trim());
    assert!(socket.try_exists().expect("live socket"));
    devbox_test_support::kill_tmux_server(tmux.socket());
    let rows = h.terminal.all_sessions(None).await.expect("stale metadata");
    assert!(rows.iter().any(|row| row.id == id && !row.alive));
    assert!(!socket.try_exists().expect("fixture stopped"));

    for read_only in [false, true] {
        let closed = CancellationToken::new();
        let output = Arc::new(Output::default());
        let result = h
            .terminal
            .attach(
                context(10, output.clone(), closed.clone(), Arc::default()),
                AttachSession {
                    id: id.clone(),
                    cols: 100,
                    rows: 30,
                    read_only,
                },
            )
            .await;
        assert!(
            matches!(&result, Err(devbox_protocol::Fail::Domain(TerminalError::NotFound { id: missing })) if missing == &id),
            "{result:?}"
        );
        assert!(closed.is_cancelled());
        assert!(output.0.lock().expect("output").is_empty());
        assert!(
            !socket.try_exists().expect("check socket after attach"),
            "attach recreated the server socket (read_only={read_only})"
        );
    }
}

#[tokio::test]
async fn cancelling_the_control_probe_reaps_only_the_owned_peers_and_snapshot() {
    interrupt_probe(true).await;
}

#[tokio::test]
async fn missing_sentinel_at_cleanup_fails_before_output_and_reaps_the_clients() {
    interrupt_probe(false).await;
}

async fn interrupt_probe(cancel: bool) {
    let h = Arc::new(support::Harness::new());
    let id = if cancel {
        seeded(&h).await
    } else {
        h.terminal
            .create(CreateSession {
                project_id: None,
                cwd: Some(h.home.path().display().to_string()),
                title: None,
                command: Some("exec sleep 60".into()),
                attach_zellij: None,
            })
            .await
            .expect("empty history")
            .id
    };
    let tmux = h.terminal.tmux();
    tmux.run(&["set-buffer", "-b", "fixture-preserved", "original"])
        .await
        .expect("unrelated buffer");
    tmux.run(&[
        "set-hook",
        "-g",
        "after-list-buffers",
        "set-buffer -b fixture-probed ready; wait-for fixture-finish-probe",
    ])
    .await
    .expect("stop the helper after it sees our snapshot");
    let closed = CancellationToken::new();
    let output = Arc::new(Output::default());
    let ctx = context(10, output.clone(), closed.clone(), Arc::default());
    let attach_h = h.clone();
    let request = tokio::spawn(async move {
        attach_h
            .terminal
            .attach(
                ctx,
                AttachSession {
                    id,
                    cols: 100,
                    rows: 30,
                    read_only: false,
                },
            )
            .await
    });
    until(async || {
        tmux.run(&["show-buffer", "-b", "fixture-probed"])
            .await
            .is_ok()
    })
    .await;
    tmux.run(&["set-hook", "-gu", "after-list-buffers"])
        .await
        .expect("remove hook");
    let buffers = || tmux.run(&["list-buffers", "-F", "#{buffer_name}"]);
    let pending = buffers().await.expect("pending snapshot");
    let owned = pending
        .lines()
        .find(|name| name.starts_with("devbox-history-"))
        .expect("owned buffer");
    assert!(!request.is_finished());
    assert!(output.0.lock().expect("output").is_empty());
    let release = || tmux.run(&["wait-for", "-S", "fixture-finish-probe"]);
    if cancel {
        closed.cancel();
        let result = support::bounded(request).await.expect("attach task");
        assert!(matches!(
            result,
            Err(devbox_protocol::Fail::Domain(
                TerminalError::StreamUnavailable {}
            ))
        ));
        release().await.expect("release hook");
    } else {
        tmux.run(&["delete-buffer", "-b", owned])
            .await
            .expect("remove sentinel");
        release().await.expect("release hook");
        let result = support::bounded(request).await.expect("attach task");
        assert!(
            matches!(result, Err(devbox_protocol::Fail::Internal(reason)) if reason.contains("sentinel cleanup failed"))
        );
        assert!(closed.is_cancelled());
    }
    assert!(
        tmux.run(&["list-clients"])
            .await
            .expect("clients")
            .is_empty()
    );
    let names = buffers().await.expect("remaining buffers");
    let mut names = names.lines().collect::<Vec<_>>();
    names.sort_unstable();
    assert_eq!(names, ["fixture-preserved", "fixture-probed"]);
    assert_eq!(
        tmux.run(&["show-buffer", "-b", "fixture-preserved"])
            .await
            .expect("user buffer"),
        "original"
    );
    assert!(output.0.lock().expect("output").is_empty());
}

#[tokio::test]
async fn closing_writer_cannot_restore_grid_during_readonly_initialization() {
    let h = Arc::new(support::Harness::new());
    let id = seeded(&h).await;
    let owner_closed = CancellationToken::new();
    let newer_closed = CancellationToken::new();
    for (stream, rows, closed) in [
        (10, 30, owner_closed.clone()),
        (11, 10, newer_closed.clone()),
    ] {
        h.terminal
            .attach(
                context(
                    stream,
                    Arc::new(Output::default()),
                    closed,
                    Arc::new(AtomicBool::new(false)),
                ),
                AttachSession {
                    id: id.clone(),
                    cols: 100,
                    rows,
                    read_only: false,
                },
            )
            .await
            .expect("writer attach");
    }
    assert_eq!(
        h.terminal
            .tmux()
            .run(&["display-message", "-p", "-t", &id, "#{pane_height}"])
            .await
            .expect("newer grid")
            .trim(),
        "10"
    );
    // Delay only the dimensions RPC after it observed 10 rows. The snapshot
    // and attach command queue is unmodified and never yields.
    h.terminal
        .tmux()
        .run(&[
            "set-hook",
            "-t",
            &id,
            "after-list-panes",
            "set-buffer -b fixture-dimensions ready; wait-for fixture-dimensions-release",
        ])
        .await
        .expect("owned dimensions gate");
    let output = Arc::new(Output::default());
    let readonly_closed = CancellationToken::new();
    let attach_h = h.clone();
    let attach_id = id.clone();
    let ctx = context(
        12,
        output.clone(),
        readonly_closed.clone(),
        Arc::new(AtomicBool::new(false)),
    );
    let request = tokio::spawn(async move {
        attach_h
            .terminal
            .attach(
                ctx,
                AttachSession {
                    id: attach_id,
                    cols: 5,
                    rows: 5,
                    read_only: true,
                },
            )
            .await
    });
    until(async || {
        h.terminal
            .tmux()
            .run(&["list-buffers", "-F", "#{buffer_name}"])
            .await
            .expect("dimensions marker")
            .contains("fixture-dimensions")
    })
    .await;
    newer_closed.cancel();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        h.terminal
            .tmux()
            .run(&["display-message", "-p", "-t", &id, "#{pane_height}"])
            .await
            .expect("grid held through readonly boundary")
            .trim(),
        "10"
    );
    h.terminal
        .tmux()
        .run(&["set-hook", "-u", "-t", &id, "after-list-panes"])
        .await
        .expect("remove dimensions hook");
    h.terminal
        .tmux()
        .run(&["wait-for", "-S", "fixture-dimensions-release"])
        .await
        .expect("release dimensions");
    let attached = request
        .await
        .expect("request task")
        .expect("readonly attach");
    assert_eq!((attached.cols, attached.rows), (100, 10));
    assert_eq!(attached.input_drain, None);
    until(async || {
        h.terminal
            .tmux()
            .run(&["display-message", "-p", "-t", &id, "#{pane_height}"])
            .await
            .expect("restored grid")
            .trim()
            == "30"
    })
    .await;
    until(async || {
        String::from_utf8_lossy(&output.0.lock().expect("output")).contains("number-00300")
    })
    .await;
    readonly_closed.cancel();
    owner_closed.cancel();
    all_rows(&output);
}

#[cfg(target_os = "linux")]
async fn assert_pending<T: std::fmt::Debug>(future: impl Future<Output = T>) {
    tokio::select! {
        biased;
        result = future => panic!("premature reply: {result:?}"),
        () = std::future::ready(()) => {}
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn wait_input_requires_fin_and_a_live_writer_even_at_zero_output_credit() {
    let h = support::Harness::new();
    let id = seeded(&h).await;
    let output = Arc::new(Output::default());
    let closed = CancellationToken::new();
    let owned = Arc::new(AtomicBool::new(false));
    let (send, input) = tokio::sync::mpsc::channel(4);
    let tx = StreamTx::new(
        14,
        0,
        Arc::new(Credit::new(0)),
        output.clone(),
        closed.clone(),
    );
    let ctx = Ctx {
        channel: 0,
        cancel: CancellationToken::new(),
        streams: Some(Arc::new(Opener {
            id: 14,
            opened: owned.clone(),
            ends: Mutex::new(Some(StreamEnds { id: 14, tx, input })),
        })),
    };
    let attached = h
        .terminal
        .attach(
            ctx.clone(),
            AttachSession {
                id: id.clone(),
                cols: 100,
                rows: 30,
                read_only: false,
            },
        )
        .await
        .expect("writable attach");
    assert_eq!(attached.input_drain, Some(true));
    let wait = |ctx| {
        h.terminal
            .wait_input(ctx, WaitTerminalInput { stream_id: 14 })
    };
    let unavailable = |error| {
        assert!(matches!(
            error,
            devbox_protocol::Fail::Domain(TerminalError::StreamUnavailable {})
        ));
    };

    // A missing FIN has a bounded wait. It does not take down the stream.
    tokio::time::pause();
    let start = tokio::time::Instant::now();
    let result = tokio::time::timeout(Duration::from_secs(6), wait(ctx.clone()))
        .await
        .expect("five-second deadline");
    assert_eq!(start.elapsed().as_secs(), 5);
    tokio::time::resume();
    unavailable(result.expect_err("no FIN"));

    let cancel = CancellationToken::new();
    let mut cancelled = std::pin::pin!(wait(Ctx {
        cancel: cancel.clone(),
        ..ctx.clone()
    }));
    assert_pending(&mut cancelled).await;
    cancel.cancel();
    unavailable(support::bounded(cancelled).await.expect_err("cancelled"));

    // Poll with input still queued, then revoke ownership before EOF wakes this query.
    send.try_send(b"input".to_vec().into())
        .expect("queued input");
    drop(send);
    let mut pending = std::pin::pin!(wait(ctx.clone()));
    assert_pending(&mut pending).await;
    owned.store(false, Ordering::SeqCst);
    unavailable(support::bounded(pending).await.expect_err("owner changed"));
    owned.store(true, Ordering::SeqCst);

    // A late query observes the same completed FIN. Output is still stalled.
    let reply = support::bounded(wait(ctx.clone())).await.expect("drained");
    assert!(reply.drained);
    assert!(output.0.lock().expect("output").is_empty());
    assert!(!closed.is_cancelled());

    // Buffered output can outlive its PTY client. A previous ACK must then expire.
    h.terminal
        .tmux()
        .run(&["detach-client", "-s", &id])
        .await
        .expect("detach the fixture client");
    until(async || wait(ctx.clone()).await.is_err()).await;
    closed.cancel();
    unavailable(
        support::bounded(wait(ctx))
            .await
            .expect_err("closed stream"),
    );
}
