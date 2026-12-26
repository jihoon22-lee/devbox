//! The host at its limits: leftovers that flood, full queues, starts that fail and signals.

mod support;

use devbox_harness::client::{HostClient, Received};
use devbox_harness::wire::{Entry, ToHost};
use std::time::Duration;
use support::hosts::{
    Host, Hosted, appears, lines, next, send, text, touch, until, until_end, write,
};
use tokio::time::{sleep, timeout};

const MB: usize = 1024 * 1024;
/// Forty lines of just under 1 MiB.
const FLOOD: &str = "for i in $(seq 40); do head -c 1048575 /dev/zero | tr '\\0' x; echo; done";
/// Leaves behind what writes 64 KiB lines as fast as they are taken, for two minutes at most.
const LEFTOVER: &str = "line=$(head -c 65535 /dev/zero | tr '\\0' x); timeout 120 yes \"$line\" &";
/// Ahead of a flood: a buffer that fills up before the test is connected loses its first lines.
const WAIT: &str = "while [ ! -e go ]; do sleep 0.05; done";
const NOTHING: Entry = Entry::End {
    code: None,
    signal: None,
};

/// A daemon that confirms all it gets, but more slowly than a flood arrives.
async fn confirming(client: &mut HostClient, last: impl Fn(&Received) -> bool) {
    let flood = async {
        for count in 1u64.. {
            let got = next(client).await;
            if last(&got) {
                return;
            }
            if count % 64 == 0 {
                send(client, ToHost::Ack { seq: got.seq }, Vec::new());
                sleep(Duration::from_millis(100)).await;
            }
        }
    };
    let ended = timeout(Duration::from_secs(60), flood).await;
    ended.expect("a flooding leftover keeps the end away");
}

#[tokio::test]
async fn a_flooding_leftover_does_not_hold_back_the_end() {
    let hosted = Hosted::new(&format!("{LEFTOVER} exit 0"));
    let host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    confirming(&mut client, |got| matches!(got.entry, Entry::End { .. })).await;
}

#[tokio::test]
async fn a_flooding_leftover_does_not_hold_back_the_tool() {
    let mut hosted = Hosted::new("sleep 30");
    hosted.start.prepare = vec![LEFTOVER.into()];
    let host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    confirming(&mut client, |got| {
        matches!(got.entry, Entry::Started { .. })
    })
    .await;
}

#[tokio::test]
async fn the_last_words_in_the_pipe_are_not_cut_off() {
    let tool = format!(
        "{WAIT}; {}; sleep 1; echo a; sleep 0.5; echo b; sleep 0.5; echo last; sleep 30 & : > done",
        FLOOD.replace("seq 40", "seq 32")
    );
    let hosted = Hosted::new(&tool);
    let host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    touch(hosted.file("go"));
    let mut seen = Vec::new();
    while seen
        .iter()
        .filter(|got: &&Received| got.body.len() > 1000)
        .count()
        < 32
    {
        seen.push(next(&mut client).await);
    }
    appears(hosted.file("done")).await;
    // The buffer is full and the tool gone: the cut comes while nothing is being read.
    sleep(Duration::from_secs(3)).await;
    let seq = seen.last().expect("entries").seq;
    send(&client, ToHost::Ack { seq }, Vec::new());
    let rest = until_end(&mut client).await;
    let out = lines(&rest, Entry::Out);
    assert_eq!(
        out.last().map(String::as_str),
        Some("last"),
        "{}",
        out.len()
    );
}

#[tokio::test]
async fn a_leftover_is_read_for_two_more_seconds() {
    let hosted =
        Hosted::new("(for i in $(seq 200); do echo x; sleep 0.2; done) & echo bye; exit 0");
    let host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    let seen = until_end(&mut client).await;
    let bye = seen.iter().find(|got| text(got) == "bye").expect("bye");
    // By the host's own clock: the leftover writes for 40 s.
    let waited = seen.last().expect("end").at_ms - bye.at_ms;
    assert!((1500..30_000).contains(&waited), "{waited} ms");
}

#[tokio::test]
async fn full_writes_and_a_full_buffer_do_not_stall_the_tool() {
    let hosted = Hosted::new(&format!("{WAIT}; {FLOOD}; {FLOOD}; wc -l"));
    let host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    touch(hosted.file("go"));
    let mut first = vec![b'x'; MB];
    first.push(b'\n');
    write(&client, 1, &first);
    for id in 2..=300 {
        write(&client, id, b"line\n");
    }
    send(&client, ToHost::CloseInput, Vec::new());
    let mut seen = Vec::new();
    let everything = async {
        loop {
            let got = next(&mut client).await;
            send(&client, ToHost::Ack { seq: got.seq }, Vec::new());
            let end = matches!(got.entry, Entry::End { .. });
            seen.push(got);
            if end {
                return;
            }
        }
    };
    let all = timeout(Duration::from_secs(60), everything).await;
    all.expect("the tool stalls");
    let lost = seen
        .iter()
        .any(|got| matches!(got.entry, Entry::Lost { .. }));
    assert!(!lost);
    let wrote = seen
        .iter()
        .filter(|got| matches!(got.entry, Entry::Wrote { .. }));
    assert_eq!(wrote.count(), 300);
    let out = lines(&seen, Entry::Out);
    assert_eq!(out.len(), 81);
    assert_eq!(out.last().map(String::as_str), Some("300"));
}

/// A tool or a preparation that cannot be started says why, and nothing of what it would run.
async fn refused_start(hosted: Hosted) -> Vec<Received> {
    let host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    let seen = until_end(&mut client).await;
    assert_eq!(seen.last().expect("end").entry, NOTHING);
    assert!(seen.iter().all(|got| !text(got).contains("secret-words")));
    seen
}

#[tokio::test]
async fn a_start_that_fails_says_why() {
    let mut hosted = Hosted::new("echo secret-words");
    hosted.start.folder = hosted.file("missing");
    let why = format!(
        "작업 폴더를 열 수 없습니다: {}",
        hosted.start.folder.display()
    );
    let seen = refused_start(hosted).await;
    assert_eq!((&seen[0].entry, text(&seen[0])), (&Entry::Err, why.clone()));
    assert_eq!(seen.len(), 2);

    let mut hosted = Hosted::new("echo secret-words");
    hosted.start.folder = hosted.file("missing");
    hosted.start.prepare = vec!["echo secret-words".into()];
    let why = format!(
        "작업 폴더를 열 수 없습니다: {}",
        hosted.start.folder.display()
    );
    let seen = refused_start(hosted).await;
    assert_eq!((&seen[0].entry, text(&seen[0])), (&Entry::Prep, why));
    let failed = Entry::PrepEnd {
        code: None,
        signal: None,
    };
    assert_eq!(seen[1].entry, failed);

    let mut hosted = Hosted::new("echo secret-words");
    hosted.start.environment = vec![("A\0B".into(), "x".into())];
    let seen = refused_start(hosted).await;
    let why = text(&seen[0]);
    assert!(why.starts_with("프로그램을 시작하지 못했습니다: "), "{why}");
}

/// Starts a host that nobody waits for children in, as under a caller that ignores SIGCHLD.
fn ignoring_children(hosted: &Hosted) -> Host {
    let inner = hosted.command();
    let mut command = hosted.daemon.environment("env");
    command
        .arg("--ignore-signal=CHLD")
        .arg(inner.get_program())
        .args(inner.get_args())
        .env("DEVBOX_AGENT_ID", &hosted.task)
        .stderr(std::process::Stdio::piped());
    hosted.launch_with(command)
}

#[tokio::test]
async fn an_unknown_exit_is_not_a_success() {
    let hosted = Hosted::new("exit 7");
    let host = ignoring_children(&hosted);
    let (mut client, _) = host.connect(0).await;
    let seen = until_end(&mut client).await;
    let end = &seen.last().expect("end").entry;
    let seven = Entry::End {
        code: Some(7),
        signal: None,
    };
    assert!(*end == NOTHING || *end == seven, "{end:?}");

    let mut hosted = Hosted::new(": > started");
    hosted.start.prepare = vec!["exit 3".into()];
    let host = ignoring_children(&hosted);
    let (mut client, _) = host.connect(0).await;
    let seen = until_end(&mut client).await;
    assert_eq!(seen.last().expect("end").entry, NOTHING);
    assert!(!hosted.file("started").exists());
}

#[tokio::test]
async fn close_input_and_terminate_stop_a_preparation() {
    for message in [ToHost::CloseInput, ToHost::Terminate] {
        let mut hosted = Hosted::new(": > started");
        hosted.start.prepare = vec!["echo preparing; sleep 30".into()];
        let host = hosted.launch();
        let (mut client, _) = host.connect(0).await;
        until(&mut client, |got| text(got) == "preparing").await;
        send(&client, message, Vec::new());
        let seen = timeout(Duration::from_secs(20), until_end(&mut client)).await;
        let seen = seen.expect("the preparation is stopped");
        assert!(matches!(seen[0].entry, Entry::PrepEnd { .. }), "{seen:?}");
        assert_eq!(seen[1].entry, NOTHING);
        assert!(!hosted.file("started").exists());
    }
}

#[tokio::test]
async fn a_hangup_leaves_the_host_alone() {
    let hosted = Hosted::new(&format!("{WAIT}; echo still here"));
    let host = hosted.launch();
    let pid = nix::unistd::Pid::from_raw(host.pid());
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGHUP).expect("hang up");
    sleep(Duration::from_millis(200)).await;
    touch(hosted.file("go"));
    let (mut client, _) = host.connect(0).await;
    let seen = until_end(&mut client).await;
    assert_eq!(lines(&seen, Entry::Out), ["still here"]);
}

#[tokio::test]
async fn a_preparation_that_ended_well_does_not_start_a_closed_tool() {
    let mut hosted = Hosted::new(": > started");
    // It fills the buffer, so its end is not taken up before something is confirmed.
    let flood = format!("{WAIT}; {}", FLOOD.replace("seq 40", "seq 32"));
    hosted.start.prepare = vec![flood, "echo $$ > preparing; : > prepared".into()];
    let host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    touch(hosted.file("go"));
    let mut seq = 0;
    for _ in 0..32 {
        seq = next(&mut client).await.seq;
    }
    appears(hosted.file("prepared")).await;
    // The marker precedes the exit of the parent shell. Close only once
    // it has exited, while the full buffer still holds back its exit record.
    let pid = std::fs::read_to_string(hosted.file("preparing")).expect("preparation shell");
    support::hosts::gone(pid.trim().parse().expect("shell pid")).await;
    send(&client, ToHost::CloseInput, Vec::new());
    send(&client, ToHost::Ack { seq }, Vec::new());
    let seen = until_end(&mut client).await;
    let ended = Entry::PrepEnd {
        code: Some(0),
        signal: None,
    };
    assert_eq!((&seen[0].entry, &seen[1].entry), (&ended, &NOTHING));
    assert!(!hosted.file("started").exists());
}
