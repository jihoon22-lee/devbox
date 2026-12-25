use crate::stream_tests::{Open, until};
use crate::*;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

fn docker(root: &Path) -> PathBuf {
    let script = root.join("docker");
    // A concurrent fork cannot inherit a writer for this checked-in executable.
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/fixtures/container-logs.py");
    std::os::unix::fs::symlink(fixture, &script).expect("link fake Docker");
    script
}
fn source(id: &str) -> ResolvedSource {
    ResolvedSource {
        source: LogSource::Container { id: id.into() },
        path: None,
    }
}
fn ctx() -> devbox_protocol::Ctx {
    devbox_protocol::Ctx {
        channel: 0,
        cancel: tokio_util::sync::CancellationToken::new(),
        streams: None,
    }
}
fn child_pid(root: &Path) -> Option<NonZeroU32> {
    std::fs::read_to_string(root.join("pid")).ok()?.parse().ok()
}
fn alive(pid: NonZeroU32) -> bool {
    Path::new("/proc")
        .join(pid.to_string())
        .try_exists()
        .expect("check fake Docker process")
}
async fn running_child(root: &Path) -> NonZeroU32 {
    // Check the same process after cancellation even if its marker disappears.
    let mut pid = None;
    until(|| {
        pid = child_pid(root);
        pid.is_some_and(alive)
    })
    .await;
    pid.expect("running fake Docker process")
}
#[test]
fn container_pid_rejects_empty_and_invalid_markers() {
    let temp = tempfile::tempdir().expect("fixture result");
    for invalid in ["", "0", "self", "..", "4294967296"] {
        std::fs::write(temp.path().join("pid"), invalid).expect("write PID marker");
        assert!(child_pid(temp.path()).is_none(), "invalid PID {invalid:?}");
    }
}
#[tokio::test]
async fn container_snapshot_search_has_stable_pipe_cursors_and_equal_timestamps() {
    let temp = tempfile::tempdir().expect("fixture result");
    let service = ObserveService::new(docker(temp.path()));
    let mut cursor = None;
    let mut rows = vec![];
    for _ in 0..7 {
        let source = source("history");
        let page = service
            .search(
                ctx(),
                SearchLogs {
                    sources: vec![source.source.clone()],
                    query: "".into(),
                    regex: false,
                    before: cursor,
                    limit: 1,
                },
                vec![source],
                vec![],
            )
            .await
            .expect("fixture result");
        rows.extend(page.items.into_iter().map(|l| (l.text, l.stream)));
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert!(cursor.is_none());
    assert_eq!(
        rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(),
        ["f", "d", "c", "e", "b", "a"]
    );
    assert_eq!(rows[0].1, LogStream::Stderr);
    assert!(!alive(child_pid(temp.path()).expect("fake Docker PID")));
    service.shutdown().await;
}
#[tokio::test]
async fn container_only_eof_delivers_backlog_then_fin_and_reaps_child() {
    for id in ["eof", "failure"] {
        let temp = tempfile::tempdir().expect("fixture result");
        let service = ObserveService::new(docker(temp.path()));
        let open = Open::new(256 * 1024);
        let source = source(id);
        service
            .open(
                open.ctx(),
                OpenLogs {
                    sources: vec![source.source.clone()],
                    from: LogFrom::Offset { offset: 0 },
                    filter: None,
                },
                vec![source],
                vec![],
            )
            .await
            .expect("fixture result");
        until(|| open.finished()).await;
        let pid = child_pid(temp.path()).expect("fake Docker PID");
        if id == "eof" {
            let rows: Vec<LogLine> = open
                .data()
                .split(|b| *b == b'\n')
                .filter(|s| !s.is_empty())
                .map(|s| serde_json::from_slice(s).expect("fixture result"))
                .collect();
            assert_eq!(
                rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
                ["a", "b", "c", "d", "e", "f"]
            );
        }
        assert!(!alive(pid), "fake Docker still running in {id} mode");
        service.shutdown().await;
    }
}
#[tokio::test]
async fn container_close_reaps_owned_child_during_idle_and_credit_wait() {
    for id in ["idle", "live"] {
        let temp = tempfile::tempdir().expect("fixture result");
        let service = ObserveService::new(docker(temp.path()));
        let open = Open::new(0);
        let source = source(id);
        service
            .open(
                open.ctx(),
                OpenLogs {
                    sources: vec![source.source.clone()],
                    from: LogFrom::Tail(Tail::Tail),
                    filter: None,
                },
                vec![source],
                vec![],
            )
            .await
            .expect("fixture result");
        let pid = running_child(temp.path()).await;
        open.closed.cancel();
        until(|| !alive(pid)).await;
        service.shutdown().await;
    }
}
#[tokio::test]
async fn container_search_cancellation_reaps_owned_child() {
    let temp = tempfile::tempdir().expect("fixture result");
    let service = std::sync::Arc::new(ObserveService::new(docker(temp.path())));
    let ctx = ctx();
    let cancel = ctx.cancel.clone();
    let work = service.clone();
    let task = tokio::spawn(async move {
        let source = source("idle");
        work.search(
            ctx,
            SearchLogs {
                sources: vec![source.source.clone()],
                query: "".into(),
                regex: false,
                before: None,
                limit: 1,
            },
            vec![source],
            vec![],
        )
        .await
    });
    let pid = running_child(temp.path()).await;
    cancel.cancel();
    assert!(task.await.expect("fixture result").is_err());
    assert!(!alive(pid));
    service.shutdown().await;
}
#[tokio::test]
async fn container_offset_skips_raw_bytes_in_each_pipe() {
    let temp = tempfile::tempdir().expect("fixture result");
    let service = ObserveService::new(docker(temp.path()));
    let open = Open::new(256 * 1024);
    let source = source("eof");
    service
        .open(
            open.ctx(),
            OpenLogs {
                sources: vec![source.source.clone()],
                from: LogFrom::Offset {
                    offset: b"2026-01-01T00:00:01Z a\n".len() as u64,
                },
                filter: None,
            },
            vec![source],
            vec![],
        )
        .await
        .expect("fixture result");
    until(|| open.finished()).await;
    let rows: Vec<LogLine> = open
        .data()
        .split(|b| *b == b'\n')
        .filter(|s| !s.is_empty())
        .map(|s| serde_json::from_slice(s).expect("fixture result"))
        .collect();
    assert_eq!(
        rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
        ["b", "c", "d", "f"]
    );
    service.shutdown().await;
}

#[tokio::test]
async fn docker_tabs_survive_live_stream_and_snapshot_search() {
    let temp = tempfile::tempdir().expect("fixture result");
    let service = ObserveService::new(docker(temp.path()));
    let open = Open::new(256 * 1024);
    let target = source("tabs");
    service
        .open(
            open.ctx(),
            OpenLogs {
                sources: vec![target.source.clone()],
                from: LogFrom::Offset { offset: 0 },
                filter: None,
            },
            vec![target.clone()],
            vec![],
        )
        .await
        .expect("fixture result");
    until(|| open.finished()).await;
    let rows: Vec<LogLine> = open
        .data()
        .split(|b| *b == b'\n')
        .filter(|s| !s.is_empty())
        .map(|s| serde_json::from_slice(s).expect("fixture result"))
        .collect();
    assert_eq!(
        rows.iter()
            .map(|r| (r.ts.as_str(), r.text.as_str()))
            .collect::<Vec<_>>(),
        [
            ("2026-01-01T00:00:01Z", "hello\tworld"),
            ("2026-01-01T00:00:02Z", "hello\twide\tworld"),
            ("2026-01-01T00:00:03Z", "final")
        ]
    );
    let page = service
        .search(
            ctx(),
            SearchLogs {
                sources: vec![target.source.clone()],
                query: "".into(),
                regex: false,
                before: None,
                limit: 256,
            },
            vec![target],
            vec![],
        )
        .await
        .expect("fixture result");
    assert_eq!(
        page.items
            .iter()
            .map(|r| (r.ts.as_str(), r.text.as_str()))
            .collect::<Vec<_>>(),
        [
            ("2026-01-01T00:00:03Z", "final"),
            ("2026-01-01T00:00:02Z", "hello\twide\tworld"),
            ("2026-01-01T00:00:01Z", "hello\tworld")
        ]
    );
    service.shutdown().await;
}

#[tokio::test]
async fn container_reaps_closed_pipes_before_an_uncredited_batch_can_finish() {
    for cancel in [false, true] {
        let temp = tempfile::tempdir().expect("fixture");
        let service = ObserveService::new(docker(temp.path()));
        let open = Open::new(0);
        let target = source("closed");
        let row = |second: u8, text: &str| {
            let mut bytes = serde_json::to_vec(&LogLine {
                src: source(&format!("{:064x}", 6)).source,
                ts: format!("2026-01-01T00:00:0{second}Z"),
                stream: LogStream::Stdout,
                text: text.into(),
            })
            .expect("encode");
            bytes.push(b'\n');
            bytes
        };
        let first_two = [row(1, "a"), row(2, "b")].concat();
        let partial_len = first_two.len() + 1;
        let expected = [first_two, row(3, "c")].concat();
        service
            .open(
                open.ctx(),
                OpenLogs {
                    sources: vec![target.source.clone()],
                    from: LogFrom::Offset { offset: 0 },
                    filter: None,
                },
                vec![target],
                vec![],
            )
            .await
            .expect("open stream");
        // Let the child close both pipes while its first row still lacks credit.
        until(|| temp.path().join("closed").exists()).await;
        let pid = running_child(temp.path()).await;
        // Row two may flush on its own at the batch deadline. Let it finish
        // so the reader can observe EOF, then stall one byte into row three.
        open.credit.add(partial_len as u32);
        until(|| open.data().len() >= partial_len).await;
        until(|| !alive(pid)).await;
        assert!(!open.finished());
        assert_eq!(open.data(), expected[..partial_len]);
        if cancel {
            open.closed.cancel();
        } else {
            open.credit.add(4096);
            until(|| open.finished()).await;
            assert_eq!(open.data(), expected);
            let rows: Vec<_> = open
                .data()
                .split(|&b| b == b'\n')
                .filter(|row| !row.is_empty())
                .map(|row| serde_json::from_slice::<LogLine>(row).expect("row").text)
                .collect();
            assert_eq!(rows, ["a", "b", "c"]);
        }
        service.shutdown().await;
    }
}

#[tokio::test]
async fn container_reaps_natural_exit_while_first_row_waits_for_credit() {
    let temp = tempfile::tempdir().expect("fixture");
    let service = ObserveService::new(docker(temp.path()));
    let open = Open::new(0);
    let target = source("eof");
    service
        .open(
            open.ctx(),
            OpenLogs {
                sources: vec![target.source.clone()],
                from: LogFrom::Offset { offset: 0 },
                filter: None,
            },
            vec![target],
            vec![],
        )
        .await
        .expect("open stream");
    // Natural exit can precede the first poll. Keep the first published PID.
    let mut pid = None;
    until(|| {
        pid = pid.or_else(|| child_pid(temp.path()));
        temp.path().join("toggle").exists() && pid.is_some_and(|pid| !alive(pid))
    })
    .await;
    assert!(open.data().is_empty());
    assert!(!open.finished());
    open.credit.add(4096);
    until(|| open.finished()).await;
    assert_eq!(open.data().iter().filter(|&&b| b == b'\n').count(), 6);
    service.shutdown().await;
}

/// A log opened at its tail starts with the last lines; one read from an offset is not cut.
#[tokio::test]
async fn a_live_container_log_starts_with_its_last_200_lines() {
    for (from, asked) in [
        (
            LogFrom::Tail(Tail::Tail),
            "logs --timestamps --follow --tail 200",
        ),
        (LogFrom::Offset { offset: 0 }, "logs --timestamps --follow"),
    ] {
        let temp = tempfile::tempdir().expect("fixture result");
        let service = ObserveService::new(docker(temp.path()));
        let open = Open::new(256 * 1024);
        let target = source("args");
        service
            .open(
                open.ctx(),
                OpenLogs {
                    sources: vec![target.source.clone()],
                    from,
                    filter: None,
                },
                vec![target],
                vec![],
            )
            .await
            .expect("fixture result");
        until(|| open.finished()).await;
        let args =
            std::fs::read_to_string(temp.path().join("args")).expect("fake Docker arguments");
        assert_eq!(args, asked);
        service.shutdown().await;
    }
}

#[tokio::test]
async fn review_stream_and_search_pin_the_container_id() {
    let temp = tempfile::tempdir().expect("fixture");
    let program = temp.path().join("docker");
    let id = "f".repeat(64);
    devbox_test_support::write_executable(
        &program,
        &format!(
            r#"#!/bin/sh
case "$1" in
 inspect) echo {id} ;;
 logs) for last do :; done
        test "$last" = "{id}" || exit 1
        echo '2026-01-01T00:00:01Z source.rs:2'
        echo private-sentinel >&2 ;;
esac"#
        ),
    );
    let service = ObserveService::new(program);
    let open = Open::new(4096);
    let target = source("db");
    let sources = vec![target.source.clone()];
    service
        .open(
            open.ctx(),
            OpenLogs {
                sources: sources.clone(),
                from: LogFrom::Tail(Tail::Tail),
                filter: None,
            },
            vec![target.clone()],
            vec![],
        )
        .await
        .expect("open");
    until(|| open.finished()).await;
    let row: LogLine = serde_json::from_slice(&open.data()).expect("one pinned line");
    assert_eq!(row.src, source(&id).source);
    let page = service
        .search(
            ctx(),
            SearchLogs {
                sources,
                query: String::new(),
                regex: false,
                before: None,
                limit: 2,
            },
            vec![target],
            vec![],
        )
        .await
        .expect("search");
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].src, row.src);
    service.shutdown().await;
}

#[tokio::test]
async fn round2_live_helper_is_stopped_before_the_exited_wrapper_is_reaped() {
    let dir = tempfile::tempdir().expect("fixture");
    let program = dir.path().join("docker");
    devbox_test_support::write_executable(
        &program,
        r#"#!/bin/sh
cd -- "$(dirname "$0")" || exit 1
/bin/sleep 12 &
echo $! > helper
echo $$ > wrapper
echo '2026-01-01T00:00:00Z last line'
"#,
    );
    let service = ObserveService::new(program);
    let open = Open::new(4096);
    let target = source(&"a".repeat(64));
    service
        .open(
            open.ctx(),
            OpenLogs {
                sources: vec![target.source.clone()],
                from: LogFrom::Tail(Tail::Tail),
                filter: None,
            },
            vec![target],
            vec![],
        )
        .await
        .expect("open");
    let pid = |name: &str| {
        std::fs::read_to_string(dir.path().join(name))
            .ok()?
            .trim()
            .parse::<NonZeroU32>()
            .ok()
    };
    until(|| pid("wrapper").is_some_and(|p| !alive(p))).await;
    let helper = pid("helper").expect("helper");
    until(|| !alive(helper) && open.finished()).await;
    let line: LogLine = serde_json::from_slice(&open.data()).expect("drained");
    assert_eq!(line.text, "last line");
    service.shutdown().await;
}
