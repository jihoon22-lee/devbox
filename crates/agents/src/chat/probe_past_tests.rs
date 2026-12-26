//! Reading conversations, against owned scripts.

use super::probe::{READ, ReadLimits, Shell, read_past};
use super::probe_tests::{Owned, gone};
use super::test_fixture::Fixture;
use devbox_harness::adapter::*;
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// A reader out of a closure.
struct Scripted<F>(F);

impl<F: FnMut(ProbeInput<'_>) -> PastStep + Send> PastReader for Scripted<F> {
    fn step(&mut self, input: ProbeInput<'_>) -> PastStep {
        (self.0)(input)
    }
    fn checked(&mut self, _: Vec<PastTalk>, _: Option<String>) -> PastStep {
        panic!("no folder check requested")
    }
}

fn wait() -> PastStep {
    PastStep::Write(Vec::new())
}

fn nothing() -> Result<PastFound, PastRefusal> {
    Ok(PastFound::List {
        talks: Vec::new(),
        next: None,
    })
}

const FAILED: Result<PastFound, PastRefusal> = Err(PastRefusal::Failed);

fn limits(bytes: usize, line: usize) -> ReadLimits {
    ReadLimits {
        time: Duration::from_secs(30),
        bytes,
        line,
    }
}

fn shell<'a>(owned: &'a Owned, folder: &'a Path) -> Shell<'a> {
    Shell::of(
        &owned.line,
        folder,
        vec![("DEVBOX_TEST_READER", "1".into())],
    )
}

/// Reads until `last` comes, and gives the sizes of the lines too.
async fn read(owned: &Owned, limits: ReadLimits) -> (Result<PastFound, PastRefusal>, Vec<usize>) {
    let sizes = Arc::new(Mutex::new(Vec::new()));
    let kept = sizes.clone();
    let reader = Scripted(move |input: ProbeInput<'_>| match input {
        ProbeInput::Line(b"last") => PastStep::Done(nothing()),
        ProbeInput::Line(line) => {
            kept.lock().expect("sizes").push(line.len());
            wait()
        }
        ProbeInput::Started => PastStep::Write(vec!["go".into()]),
        // Nothing but the end of the tool is told of it.
        other => {
            assert_eq!(other, ProbeInput::Ended { stderr: "" });
            wait()
        }
    });
    let stop = std::future::pending();
    let folder = owned.folder();
    let shell = shell(owned, &folder);
    let read = read_past(
        &Fixture::new().svc,
        None,
        shell,
        &[],
        Box::new(reader),
        limits,
        stop,
    )
    .await;
    let sizes = sizes.lock().expect("sizes").clone();
    (read, sizes)
}

#[test]
fn the_limits_are_those_of_one_import() {
    assert_eq!(READ.time, Duration::from_secs(30));
    assert_eq!(READ.bytes, 32 * 1024 * 1024);
    assert_eq!(READ.line, 16 * 1024 * 1024);
}

#[tokio::test(start_paused = true)]
async fn a_history_reader_waits_for_the_first_opening() {
    use devbox_harness::adapter::Family;
    let f = super::test_fixture::Fixture::new();
    let turn = f
        .svc
        .chats
        .firsts
        .turn("opencode", f.svc.turn_limit(), false)
        .expect("first opening");
    let read = f.svc.reader_turn(Family::OpenCode, "opencode");
    tokio::pin!(read);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(20), &mut read)
            .await
            .is_err()
    );
    drop(turn);
    assert!(read.await.is_some());
}

#[tokio::test]
async fn a_tool_is_read_in_the_folder_of_devbox_and_leaves_nothing() {
    let owned = Owned::script(
        "read -r line\nsleep 30 &\necho $! > \"$here/child\"\necho $$ > \"$here/self\"\n\
         echo \"$line $DEVBOX_TEST_READER $PWD\" > \"$here/seen\"\necho last\nexec sleep 30\n",
    );
    let (read, _) = read(&owned, READ).await;
    assert_eq!(read, nothing());
    let folder = owned.folder();
    let seen = owned.read("seen");
    let cwd = Path::new(
        seen.trim_end()
            .strip_prefix("go 1 ")
            .expect("reader environment"),
    );
    assert_eq!(cwd.parent(), Some(folder.as_path()));
    assert!(!cwd.exists());
    for pid in ["self", "child"] {
        gone(&owned.read(pid), Duration::from_millis(500)).await;
    }
    assert_eq!(std::fs::read_dir(&folder).expect("folder").count(), 0);
}

#[tokio::test]
async fn more_than_the_limits_ends_the_tool_at_once() {
    // Three lines of 100 bytes, and one more to come that nobody waits for.
    let body = "echo $$ > \"$here/self\"\nread -r line\nl=$(printf '%099d' 0)\n\
                echo $l; echo $l; echo $l\nexec sleep 30\n";
    for (limits, lines) in [(limits(250, 1000), 2), (limits(1000, 98), 0)] {
        let owned = Owned::script(body);
        let started = Instant::now();
        assert_eq!(read(&owned, limits).await, (FAILED, vec![99; lines]));
        assert!(started.elapsed() < Duration::from_secs(10));
        gone(&owned.read("self"), Duration::from_millis(500)).await;
    }
    // Just as much as may come.
    let owned = Owned::script("read -r line\necho 12345\necho last\n");
    assert_eq!(read(&owned, limits(11, 5)).await, (nothing(), vec![5]));
}

#[tokio::test]
async fn a_tool_that_says_no_more_or_ends_has_failed() {
    let owned = Owned::script("echo $$ > \"$here/self\"\nexec sleep 30\n");
    let short = ReadLimits {
        time: Duration::from_millis(300),
        ..READ
    };
    assert_eq!(read(&owned, short).await.0, FAILED);
    gone(&owned.read("self"), Duration::from_millis(500)).await;
    let owned = Owned::script("echo 'the words of a conversation' >&2\nexit 1\n");
    assert_eq!(read(&owned, READ).await.0, FAILED);
}

#[tokio::test]
async fn a_daemon_that_stops_ends_the_tool() {
    let owned = Owned::script("echo $$ > \"$here/self\"\necho 1\nexec sleep 30\n");
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let mut stop = Some(stop);
    let reader = Scripted(move |input: ProbeInput<'_>| {
        if let ProbeInput::Line(_) = input {
            let _ = stop.take().expect("one line").send(());
        }
        wait()
    });
    let stopped = async {
        let _ = stopped.await;
    };
    let folder = owned.folder();
    let read = read_past(
        &Fixture::new().svc,
        None,
        shell(&owned, &folder),
        &[],
        Box::new(reader),
        READ,
        stopped,
    )
    .await;
    assert_eq!(read, FAILED);
    gone(&owned.read("self"), Duration::from_millis(500)).await;

    // One that stops already starts nothing.
    let owned = Owned::script(": > \"$here/started\"\n");
    let reader = Box::new(Scripted(|_: ProbeInput<'_>| wait()));
    let now = std::future::ready(());
    let folder = owned.folder();
    let read = read_past(
        &Fixture::new().svc,
        None,
        shell(&owned, &folder),
        &[],
        reader,
        READ,
        now,
    )
    .await;
    assert_eq!(read, FAILED);
    assert!(!owned.dir.path().join("started").exists());
}

#[tokio::test]
async fn only_standard_output_counts_against_the_history_limit() {
    let owned = Owned::script("read -r line\nprintf '%05000d' 0 >&2\necho last\n");
    assert_eq!(read(&owned, limits(5, 5)).await.0, nothing());
}
