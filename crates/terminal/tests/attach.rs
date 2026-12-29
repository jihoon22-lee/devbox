mod support;
use devbox_protocol::stream::{
    Credit, StreamEnds, StreamError, StreamOpener, StreamSink, StreamTx,
};
use devbox_terminal::*;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
struct Sink;
impl StreamSink for Sink {
    fn push(
        &self,
        _: devbox_protocol::frame::Frame,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + '_>> {
        Box::pin(async { true })
    }
}
struct Opener(Mutex<Option<StreamEnds>>);
impl StreamOpener for Opener {
    fn open(&self) -> Result<StreamEnds, StreamError> {
        self.0
            .lock()
            .expect("opener")
            .take()
            .ok_or(StreamError::Closed)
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
#[tokio::test]
async fn zero_credit_history_does_not_starve_input_or_attachment_cleanup() {
    let h = support::Harness::new();
    let terminal = h
        .terminal
        .create(CreateSession {
            project_id: None,
            cwd: Some(h.home.path().display().to_string()),
            title: None,
            command: Some("bash --norc --noprofile".into()),
            attach_zellij: None,
        })
        .await
        .expect("create");
    h.terminal
        .tmux()
        .run(&[
            "send-keys",
            "-t",
            &terminal.id,
            "for i in $(seq 1 80); do echo row-$i; done",
            "Enter",
        ])
        .await
        .expect("history");
    until(async || {
        !h.terminal
            .tmux()
            .capture_history(&terminal.id, 2000)
            .await
            .expect("capture")
            .is_empty()
    })
    .await;
    let closed = CancellationToken::new();
    let (input, rx) = tokio::sync::mpsc::channel(4);
    let tx = StreamTx::new(
        1,
        0,
        Arc::new(Credit::new(0)),
        Arc::new(Sink),
        closed.clone(),
    );
    let ctx = devbox_protocol::Ctx {
        channel: 0,
        cancel: CancellationToken::new(),
        streams: Some(Arc::new(Opener(Mutex::new(Some(StreamEnds {
            id: 1,
            tx,
            input: rx,
        }))))),
    };
    let attached = h
        .terminal
        .attach(
            ctx,
            AttachSession {
                id: terminal.id.clone(),
                cols: 100,
                rows: 30,
                read_only: false,
            },
        )
        .await
        .expect("attach");
    assert_eq!((attached.cols, attached.rows), (100, 30));
    // The app sends Shift+Enter as an extended key only when this instance's server is 3.5+.
    let version = std::process::Command::new("tmux")
        .args(["-L", h.terminal.tmux().socket()])
        .args(["display-message", "-p", "#{version}"])
        .env_remove("TMUX")
        .env_remove("TMUX_TMPDIR")
        .output()
        .expect("server version");
    let version = String::from_utf8_lossy(&version.stdout);
    assert_eq!(
        attached.extended_keys,
        tmux::supports_extended_keys(&version),
        "{version}"
    );
    until(async || {
        let clients = h
            .terminal
            .tmux()
            .run(&[
                "list-clients",
                "-t",
                &terminal.id,
                "-F",
                "#{client_pid} #{client_height}",
            ])
            .await
            .expect("clients");
        clients.lines().count() == 1 && clients.split_whitespace().count() == 2
    })
    .await;
    let pid = h
        .terminal
        .tmux()
        .run(&["list-clients", "-t", &terminal.id, "-F", "#{client_pid}"])
        .await
        .expect("pid");
    input
        .send(b"touch credit-stalled-input\r".to_vec().into())
        .await
        .expect("input");
    until(async || h.home.path().join("credit-stalled-input").exists()).await;
    closed.cancel();
    until(async || !std::path::Path::new(&format!("/proc/{}", pid.trim())).exists()).await;
    assert!(
        h.terminal
            .tmux()
            .run(&["list-buffers", "-F", "#{buffer_name}"])
            .await
            .expect("buffers")
            .is_empty()
    );
    assert!(
        h.terminal
            .tmux()
            .list()
            .await
            .expect("live sessions")
            .iter()
            .any(|s| s.name == terminal.id)
    );
}
#[tokio::test]
async fn cancelled_request_and_missing_stream_support_do_not_spawn_attach_clients() {
    let h = support::Harness::new();
    let terminal = h
        .terminal
        .create(CreateSession {
            project_id: None,
            cwd: Some(h.home.path().display().to_string()),
            title: None,
            command: Some("bash --norc --noprofile".into()),
            attach_zellij: None,
        })
        .await
        .expect("create");
    for cancelled in [false, true] {
        let cancel = CancellationToken::new();
        if cancelled {
            cancel.cancel();
        }
        let error = h
            .terminal
            .attach(
                devbox_protocol::Ctx {
                    channel: 0,
                    cancel,
                    streams: None,
                },
                AttachSession {
                    id: terminal.id.clone(),
                    cols: 80,
                    rows: 24,
                    read_only: true,
                },
            )
            .await
            .expect_err("unavailable");
        assert!(matches!(
            error,
            devbox_protocol::Fail::Domain(TerminalError::StreamUnavailable {})
        ));
        assert!(
            h.terminal
                .tmux()
                .run(&["list-clients", "-t", &terminal.id])
                .await
                .expect("clients")
                .is_empty()
        );
    }
}

#[tokio::test]
async fn read_only_attach_reports_the_actual_grid_without_resizing_it() {
    let h = support::Harness::new();
    let terminal = h
        .terminal
        .create(CreateSession {
            project_id: None,
            cwd: Some(h.home.path().display().to_string()),
            title: None,
            command: Some("bash --norc --noprofile".into()),
            attach_zellij: None,
        })
        .await
        .expect("create");
    let pane_size = || async {
        h.terminal
            .tmux()
            .run(&[
                "list-panes",
                "-t",
                &terminal.id,
                "-F",
                "#{pane_width} #{pane_height}",
            ])
            .await
            .expect("grid")
    };
    let before = pane_size().await;
    let actual: Vec<u16> = before
        .split_whitespace()
        .map(|v| v.parse().expect("dimension"))
        .collect();
    let closed = CancellationToken::new();
    let (_input, input) = tokio::sync::mpsc::channel(4);
    let ctx = devbox_protocol::Ctx {
        channel: 0,
        cancel: CancellationToken::new(),
        streams: Some(Arc::new(Opener(Mutex::new(Some(StreamEnds {
            id: 1,
            tx: StreamTx::new(
                1,
                0,
                Arc::new(Credit::new(0)),
                Arc::new(Sink),
                closed.clone(),
            ),
            input,
        }))))),
    };
    let attached = h
        .terminal
        .attach(
            ctx,
            AttachSession {
                id: terminal.id.clone(),
                cols: 5,
                rows: 5,
                read_only: true,
            },
        )
        .await
        .expect("read-only attach");
    assert_eq!((attached.cols, attached.rows), (actual[0], actual[1]));
    until(async || {
        !h.terminal
            .tmux()
            .run(&["list-clients", "-t", &terminal.id])
            .await
            .expect("clients")
            .is_empty()
    })
    .await;
    assert_eq!(before, pane_size().await);
    closed.cancel();
}

/// Every writable attach asks the instance's running server for its version. `tmux -V` only names the
/// binary on PATH, and the server can be older: it outlives a tmux upgrade or a PATH change.
#[cfg(unix)]
#[tokio::test]
async fn only_writable_attachments_query_the_running_server_for_extended_keys() {
    const CHILD: &str = "DEVBOX_TEST_TERMINAL_SERVER_VERSION";
    if let Some(dir) = std::env::var_os(CHILD) {
        server_version_child(dir.into()).await;
        return;
    }
    // PATH changes only in an owned child, never the test runner. Its wrapper prints
    // `client-version` for `tmux -V` and `server-version` for the `#{version}` format, where
    // `fail` omits that field. Everything else runs the installed tmux.
    let real = std::process::Command::new("sh")
        .args(["-c", "command -v tmux"])
        .output()
        .expect("locate installed tmux");
    assert!(real.status.success());
    let real = String::from_utf8(real.stdout).expect("tmux executable path");
    let fixture = tempfile::tempdir().expect("owned wrapper directory");
    let wrapper = fixture.path().join("tmux");
    devbox_test_support::write_executable(
        &wrapper,
        &format!(
            r#"#!/bin/sh
case "$5" in
    -C|if-shell) echo "$1 $5" ;;
    *) echo "$5" ;;
esac >> "$DEVBOX_TEST_TERMINAL_SERVER_VERSION/processes"
# On the fallback path both subprocesses must still start concurrently.
marker="$DEVBOX_TEST_TERMINAL_SERVER_VERSION/reading"
if [ "$5" = show-buffer ]; then touch "$marker"; fi
if [ "$5" = list-clients ] && [ "$6" = -t ]; then
    echo pid-check >> "$DEVBOX_TEST_TERMINAL_SERVER_VERSION/processes"
    tries=0
    while [ ! -e "$marker" ]; do
        tries=$((tries+1))
        if [ "$tries" = 100 ]; then echo 'buffer reader blocked' >&2; exit 1; fi
        sleep 0.02
    done
fi
for arg in "$@"; do
    shift
    case "$arg" in
        -V) exec cat "$DEVBOX_TEST_TERMINAL_SERVER_VERSION/client-version" ;;
        devbox-grid-ready-*' #{{session_name}} #{{version}}')
            touch "$DEVBOX_TEST_TERMINAL_SERVER_VERSION/queried"
            read -r version < "$DEVBOX_TEST_TERMINAL_SERVER_VERSION/server-version"
            if [ "$version" = fail ]; then version=; fi
            arg="${{arg%% *}} #{{session_name}} $version" ;;
    esac
    set -- "$@" "$arg"
done
exec {real} "$@"
"#,
            real = devbox_core::sh_quote(real.trim())
        ),
    );
    let path = std::env::join_paths(std::iter::once(fixture.path().to_path_buf()).chain(
        std::env::split_paths(&std::env::var_os("PATH").expect("runner PATH")),
    ))
    .expect("child-only PATH");
    let mut child = tokio::process::Command::new(std::env::current_exe().expect("test executable"));
    child
        .args([
            "--exact",
            "only_writable_attachments_query_the_running_server_for_extended_keys",
            "--nocapture",
        ])
        .env(CHILD, fixture.path())
        .env("PATH", path)
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(20), child.output())
        .await
        .expect("isolated attach fixture deadline")
        .expect("fixture subprocess");
    assert!(
        output.status.success(),
        "isolated attach fixture: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_gone_session_with_a_live_prefix_neighbour_never_attaches_to_that_neighbour() {
    let h = support::Harness::new();
    let terminal = h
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
    let tmux = h.terminal.tmux();
    let neighbor = format!("{}-other", terminal.id);
    tmux.run(&["new-session", "-d", "-s", &neighbor, "exec sleep 60"])
        .await
        .expect("neighbour");
    tmux.kill_session(&terminal.id)
        .await
        .expect("close the original");
    for read_only in [false, true] {
        let closed = CancellationToken::new();
        let (_sender, input) = tokio::sync::mpsc::channel(4);
        let ctx = devbox_protocol::Ctx {
            channel: 0,
            cancel: CancellationToken::new(),
            streams: Some(Arc::new(Opener(Mutex::new(Some(StreamEnds {
                id: 1,
                tx: StreamTx::new(
                    1,
                    0,
                    Arc::new(Credit::new(0)),
                    Arc::new(Sink),
                    closed.clone(),
                ),
                input,
            }))))),
        };
        let result = h
            .terminal
            .attach(
                ctx,
                AttachSession {
                    id: terminal.id.clone(),
                    cols: 92,
                    rows: 37,
                    read_only,
                },
            )
            .await;
        assert!(
            matches!(result,Err(devbox_protocol::Fail::Domain(TerminalError::NotFound {ref id})) if id==&terminal.id),
            "{result:?}"
        );
        assert!(closed.is_cancelled());
        assert!(
            tmux.run(&["list-clients", "-t", &neighbor])
                .await
                .expect("survivor")
                .is_empty()
        );
    }
}
#[cfg(unix)]
async fn server_version_child(dir: std::path::PathBuf) {
    let h = support::Harness::new();
    let terminal = h
        .terminal
        .create(CreateSession {
            project_id: None,
            cwd: Some(h.home.path().display().to_string()),
            title: None,
            command: Some(
                "read answer; for i in $(seq 60); do echo line-$i; done; exec sleep 60".into(),
            ),
            attach_zellij: None,
        })
        .await
        .expect("create");
    let tmux = h.terminal.tmux();
    for (client, server, read_only, expected) in [
        // A 3.4 server that outlived an upgrade of the binary to 3.6.
        ("tmux 3.6", "3.4", false, false),
        // A failed question is false, and is not kept: the next attach asks again.
        ("tmux 3.6", "fail", false, false),
        ("tmux 3.4", "3.6", false, true),
        ("tmux 3.4", "3.6", true, false),
    ] {
        if server == "fail" {
            // A control-command error before removal must leave the snapshot
            // available to the existing PID check + raw buffer reader.
            tmux.run(&[
                "set-hook",
                "-g",
                "after-list-buffers",
                "show-buffer -b fixture-missing",
            ])
            .await
            .expect("interrupt the control probe");
        }
        if server == "3.6" && !read_only {
            tmux.run(&["send-keys", "-t", &terminal.id, "Enter"])
                .await
                .expect("seed real scrollback");
            until(async || {
                tmux.capture_tail(&terminal.id, 1)
                    .await
                    .expect("seed")
                    .contains("line-60")
            })
            .await;
        }
        std::fs::write(dir.join("client-version"), format!("{client}\n")).expect("version");
        std::fs::write(dir.join("server-version"), format!("{server}\n")).expect("version");
        let processes = dir.join("processes");
        std::fs::write(&processes, "").expect("reset processes");
        let closed = CancellationToken::new();
        let (_input, input) = tokio::sync::mpsc::channel(4);
        let ctx = devbox_protocol::Ctx {
            channel: 0,
            cancel: CancellationToken::new(),
            streams: Some(Arc::new(Opener(Mutex::new(Some(StreamEnds {
                id: 1,
                tx: StreamTx::new(
                    1,
                    0,
                    Arc::new(Credit::new(0)),
                    Arc::new(Sink),
                    closed.clone(),
                ),
                input,
            }))))),
        };
        let attached = h
            .terminal
            .attach(
                ctx,
                AttachSession {
                    id: terminal.id.clone(),
                    cols: 80,
                    rows: 24,
                    read_only,
                },
            )
            .await
            .expect("attach");
        let probe = dir.join("queried");
        assert_eq!(probe.exists(), !read_only);
        if !read_only {
            std::fs::remove_file(probe).expect("remove version probe marker");
        }
        assert_eq!(
            attached.extended_keys, expected,
            "tmux -V {client:?}, server {server:?}"
        );
        let calls = std::fs::read_to_string(processes).expect("attach processes");
        let separate_probe = calls
            .lines()
            .any(|op| matches!(op, "display-message" | "has-session" | "list-sessions"));
        assert!(
            !separate_probe,
            "attach should use the grid client: {calls}"
        );
        if server == "fail" {
            tmux.run(&["set-hook", "-gu", "after-list-buffers"])
                .await
                .expect("restore probe");
        }
        assert_eq!(
            calls.contains("pid-check"),
            read_only || server == "fail",
            "{calls}"
        );
        assert_eq!(
            calls.lines().filter(|op| *op == "show-buffer").count(),
            usize::from(server != "3.4"),
            "read raw bytes on control failure, with history or without a helper: {calls}"
        );
        // Only the first attach has no concurrent cleanup of an earlier stream.
        if server == "3.4" {
            let mut commands = calls.lines().collect::<Vec<_>>();
            commands.sort_unstable();
            assert_eq!(
                commands,
                ["-NL -C", "-NL if-shell"],
                "neither client may start the server, and empty history needs only these two"
            );
            assert!(
                tmux.run(&["list-buffers"])
                    .await
                    .expect("buffers")
                    .is_empty(),
                "the control client must release its sentinel before attach returns"
            );
        }
        closed.cancel();
    }
    tmux.kill_session(&terminal.id).await.expect("end session");
    for read_only in [false, true] {
        let error = h
            .terminal
            .attach(
                devbox_protocol::Ctx {
                    channel: 0,
                    cancel: Default::default(),
                    streams: None,
                },
                AttachSession {
                    id: terminal.id.clone(),
                    cols: 80,
                    rows: 24,
                    read_only,
                },
            )
            .await
            .expect_err("ended session");
        assert!(matches!(
            error,
            devbox_protocol::Fail::Domain(TerminalError::NotFound { .. })
        ));
    }
}
