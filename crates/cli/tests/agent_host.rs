//! The real `devbox agent-host` with short shell lines for tools.

mod support;

use devbox_harness::client::{ConnectError, HostClient, Received};
use devbox_harness::wire::{
    Entry, FromHost, PROTOCOL, RefuseReason, Stream, ToHost, read_frame, write_frame,
};
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;
use support::hosts::{Host, Hosted, PATIENCE, alive, gone};
use tokio::io::AsyncWriteExt;
use tokio::net::UnixStream;
use tokio::time::{sleep, timeout};

const MB: usize = 1024 * 1024;
/// Forty lines of just under 1 MiB.
const FLOOD: &str = "for i in $(seq 40); do head -c 1048575 /dev/zero | tr '\\0' x; echo; done";

async fn next(client: &mut HostClient) -> Received {
    let got = timeout(PATIENCE, client.next()).await;
    got.expect("no entry in time")
        .expect("the connection ended")
}

async fn until(client: &mut HostClient, last: impl Fn(&Received) -> bool) -> Vec<Received> {
    let mut seen = Vec::new();
    loop {
        let entry = next(client).await;
        let done = last(&entry);
        seen.push(entry);
        if done {
            return seen;
        }
    }
}

async fn until_end(client: &mut HostClient) -> Vec<Received> {
    until(client, |got| matches!(got.entry, Entry::End { .. })).await
}

async fn closes(client: &mut HostClient) {
    timeout(PATIENCE, async { while client.next().await.is_some() {} })
        .await
        .expect("the connection stays open");
}

fn text(got: &Received) -> String {
    String::from_utf8_lossy(&got.body).into_owned()
}

fn lines(seen: &[Received], entry: Entry) -> Vec<String> {
    seen.iter()
        .filter(|got| got.entry == entry)
        .map(text)
        .collect()
}

fn send(client: &HostClient, message: ToHost, body: Vec<u8>) {
    client.send(message, body).expect("send");
}

fn write(client: &HostClient, id: u64, body: &[u8]) {
    send(client, ToHost::Write { id }, body.to_vec());
}

fn touch(path: std::path::PathBuf) {
    std::fs::write(path, "").expect("marker");
}

async fn appears(path: std::path::PathBuf) {
    timeout(PATIENCE, async {
        while !path.exists() {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("marker in time");
}

/// A connection by hand, after the host's `Hello`.
async fn raw(host: &Host) -> (UnixStream, u64) {
    let mut stream = UnixStream::connect(host.socket()).await.expect("connect");
    let hello = ToHost::Hello {
        protocol: PROTOCOL,
        task: host.target.task.clone(),
        generation: 1,
        after: 0,
    };
    write_frame(&mut stream, &hello, &[]).await.expect("hello");
    let reply = timeout(PATIENCE, read_frame::<FromHost>(&mut stream)).await;
    let reply = reply
        .expect("reply in time")
        .expect("reply")
        .expect("reply");
    let FromHost::Hello { last_write, .. } = reply.0 else {
        panic!("{:?}", reply.0);
    };
    (stream, last_write)
}

/// Stops sending and waits until the host has read everything and closed.
async fn finish(mut stream: UnixStream) {
    stream.shutdown().await.expect("shutdown");
    timeout(PATIENCE, async {
        while matches!(read_frame::<FromHost>(&mut stream).await, Ok(Some(_))) {}
    })
    .await
    .expect("the host closes");
}

#[tokio::test]
async fn the_daemon_can_go_and_come_back() {
    let hosted = Hosted::new("for i in $(seq 100); do echo $i; sleep 0.01; done");
    let host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    let seen = until(&mut client, |got| text(got) == "40").await;
    let after = seen.last().expect("entries").seq;
    drop(client);
    sleep(Duration::from_millis(100)).await;
    let (mut client, _) = host.connect(after).await;
    let seen = until_end(&mut client).await;
    let expected: Vec<String> = (41..=100).map(|i| i.to_string()).collect();
    assert_eq!(lines(&seen, Entry::Out), expected);
}

#[tokio::test]
async fn a_message_left_in_the_old_connection_never_runs() {
    let hosted = Hosted::new("while [ ! -e go ]; do sleep 0.05; done; wc -l");
    let host = hosted.launch();
    let (client, _) = host.connect(0).await;
    let mut first = vec![b'x'; MB];
    first.push(b'\n');
    write(&client, 1, &first);
    for id in 2..=300 {
        write(&client, id, b"line\n");
    }
    // The host stops taking at 256; the rest waits in the socket and in this client.
    sleep(Duration::from_millis(500)).await;
    let (mut client, hello) = host.connect(0).await;
    // No lower bound: on a loaded machine the host may not have got to the first write yet.
    assert!(hello.last_write < 300, "{}", hello.last_write);
    touch(hosted.file("go"));
    send(&client, ToHost::CloseInput, Vec::new());
    let seen = until_end(&mut client).await;
    let count = lines(&seen, Entry::Out);
    assert_eq!(count, [hello.last_write.to_string()]);
}

#[tokio::test]
async fn a_finished_write_is_never_forgotten() {
    let tool = format!(
        "read a; read b; read c; while [ ! -e go ]; do sleep 0.05; done; {FLOOD}; : > done; sleep 300"
    );
    let hosted = Hosted::new(&tool);
    let host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    for id in 1..=3 {
        write(&client, id, b"line\n");
    }
    until(&mut client, |got| got.entry == Entry::Wrote { id: 3 }).await;
    drop(client);
    touch(hosted.file("go"));
    appears(hosted.file("done")).await;

    let (mut old, _) = host.connect(0).await;
    let (mut client, hello) = host.connect(0).await;
    closes(&mut old).await;
    assert_eq!(hello.last_write, 3);
    let seen = until(&mut client, |got| got.seq + 1 >= hello.next_seq).await;
    for id in 1..=3 {
        let wrote = seen.iter().filter(|got| got.entry == Entry::Wrote { id });
        assert_eq!(wrote.count(), 1, "write {id}");
    }
    let lost = seen
        .iter()
        .any(|got| matches!(got.entry, Entry::Lost { .. }));
    assert!(lost);
}

#[tokio::test]
async fn a_write_cut_in_the_middle_does_not_happen() {
    let hosted = Hosted::new("wc -c");
    let host = hosted.launch();
    let (mut stream, _) = raw(&host).await;
    let mut frame = Vec::new();
    write_frame(&mut frame, &ToHost::Write { id: 1 }, b"never\n")
        .await
        .expect("frame");
    stream
        .write_all(&frame[..frame.len() / 2])
        .await
        .expect("half");
    finish(stream).await;
    let (mut client, hello) = host.connect(0).await;
    assert_eq!(hello.last_write, 0);
    send(&client, ToHost::CloseInput, Vec::new());
    let seen = until_end(&mut client).await;
    assert_eq!(lines(&seen, Entry::Out), ["0"]);
}

#[tokio::test]
async fn a_tool_that_stops_reading_does_not_block() {
    let hosted = Hosted::new("while [ ! -e go ]; do echo tick; sleep 0.05; done");
    let host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    write(&client, 1, &vec![b'x'; MB]);
    write(&client, 2, b"two\n");
    write(&client, 3, b"three\n");
    let tick = |got: &Received| text(got) == "tick";
    for _ in 0..5 {
        until(&mut client, tick).await;
    }
    touch(hosted.file("go"));
    let seen = until_end(&mut client).await;
    let results: Vec<Entry> = seen
        .iter()
        .filter(|got| got.entry != Entry::Out)
        .map(|got| got.entry.clone())
        .collect();
    let end = Entry::End {
        code: Some(0),
        signal: None,
    };
    let failed = |id| Entry::WriteFailed { id };
    assert_eq!(
        results[results.len() - 4..],
        [failed(1), failed(2), failed(3), end]
    );

    let (mut stream, _) = raw(&host).await;
    write_frame(&mut stream, &ToHost::Write { id: 4 }, b"late\n")
        .await
        .expect("late write");
    finish(stream).await;
    let (_client, hello) = host.connect(0).await;
    assert_eq!(hello.last_write, 3);
    assert_eq!(hello.next_seq, seen.last().expect("end").seq + 1);
}

#[tokio::test]
async fn a_slow_daemon_loses_nothing() {
    let hosted = Hosted::new(FLOOD);
    let host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    let mut seen = Vec::new();
    let mut bytes = 0;
    while bytes < 31 * MB {
        let got = next(&mut client).await;
        bytes += got.body.len();
        seen.push(got);
    }
    let quiet = tokio::time::Instant::now() + Duration::from_secs(3);
    while let Ok(got) = tokio::time::timeout_at(quiet, client.next()).await {
        let got = got.expect("the connection stays");
        bytes += got.body.len();
        seen.push(got);
    }
    assert!(bytes <= 33 * MB, "{bytes} bytes without a confirmation");
    let ack = |client: &HostClient, seq| send(client, ToHost::Ack { seq }, Vec::new());
    ack(&client, seen.last().expect("entries").seq);
    loop {
        let got = next(&mut client).await;
        ack(&client, got.seq);
        let end = matches!(got.entry, Entry::End { .. });
        seen.push(got);
        if end {
            break;
        }
    }
    let out = lines(&seen, Entry::Out);
    assert_eq!(out.len(), 40);
    assert!(out.iter().all(|line| line.len() == MB - 1));
    let lost = seen
        .iter()
        .any(|got| matches!(got.entry, Entry::Lost { .. }));
    assert!(!lost);
}

#[tokio::test]
async fn the_end_waits_for_the_daemon() {
    let end = Entry::End {
        code: Some(7),
        signal: None,
    };
    let hosted = Hosted::new("exit 7");
    let mut host = hosted.launch();
    sleep(Duration::from_secs(3)).await;
    let (mut client, _) = host.connect(0).await;
    let last = until_end(&mut client).await.pop().expect("end");
    assert_eq!(last.entry, end);
    send(&client, ToHost::Ack { seq: last.seq }, Vec::new());
    assert!(host.exits().await.success());
    assert!(!host.socket().exists());

    let hosted = Hosted::new("exit 7");
    let mut host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    let last = until_end(&mut client).await.pop().expect("end");
    drop(client);
    sleep(Duration::from_millis(200)).await;
    assert!(alive(host.pid()), "it waits for the confirmation");
    let (_client, hello) = host.connect(last.seq).await;
    assert_eq!(hello.next_seq, last.seq + 1);
    assert!(host.exits().await.success());
    assert!(!host.socket().exists());
}

#[tokio::test]
async fn numbers_that_do_not_fit_are_named() {
    let hosted = Hosted::new("seq 50; read a; sleep 300");
    let host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    until(&mut client, |got| text(got) == "50").await;
    send(&client, ToHost::Ack { seq: 40 }, Vec::new());
    // Its result says that the confirmation before it was taken.
    write(&client, 1, b"go\n");
    until(&mut client, |got| got.entry == Entry::Wrote { id: 1 }).await;

    let (mut client, hello) = host.connect(10).await;
    assert_eq!(hello.first_seq, 41);
    let first = next(&mut client).await;
    assert_eq!(first.entry, Entry::Lost { from: 11, to: 40 });
    assert_eq!(first.seq, 40);
    assert_eq!(next(&mut client).await.seq, 41);

    let refused = timeout(PATIENCE, HostClient::connect(&host.target, hello.next_seq)).await;
    assert!(matches!(
        refused.expect("answer"),
        Err(ConnectError::Refused {
            reason: RefuseReason::Target,
            ..
        })
    ));
}

#[tokio::test]
async fn preparation_runs_first() {
    let mut hosted = Hosted::new(": > started");
    hosted.start.prepare = vec!["echo one".into(), "exit 3".into()];
    let host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    let seen = until_end(&mut client).await;
    let got: Vec<Entry> = seen.iter().map(|got| got.entry.clone()).collect();
    let failed = Entry::PrepEnd {
        code: Some(3),
        signal: None,
    };
    let end = Entry::End {
        code: None,
        signal: None,
    };
    assert_eq!(got, [Entry::Prep, failed, end]);
    assert_eq!(text(&seen[0]), "one");
    assert!(!hosted.file("started").exists());

    let mut hosted = Hosted::new("echo \"$PATH\"");
    hosted.start.prepare = vec!["echo \"$PATH\"".into()];
    hosted.start.path = Some("/only/for/the/tool:/usr/bin:/bin".into());
    let host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    let seen = until_end(&mut client).await;
    assert!(!lines(&seen, Entry::Prep)[0].contains("/only/for/the/tool"));
    assert_eq!(
        lines(&seen, Entry::Out),
        ["/only/for/the/tool:/usr/bin:/bin"]
    );

    // What the preparation leaves running neither holds the tool back nor is stopped.
    let mut hosted = Hosted::new("kill -0 $(cat left) && echo there");
    hosted.start.prepare = vec!["sleep 60 & echo $! > left".into()];
    let host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    let seen = timeout(Duration::from_secs(30), until_end(&mut client)).await;
    let seen = seen.expect("the preparation ends without its background process");
    let done = Entry::PrepEnd {
        code: Some(0),
        signal: None,
    };
    assert_eq!(seen[0].entry, done);
    assert!(matches!(seen[1].entry, Entry::Started { .. }));
    assert_eq!(lines(&seen, Entry::Out), ["there"]);
}

#[tokio::test]
async fn the_tool_gets_a_clean_environment() {
    let mut hosted = Hosted::new("env");
    hosted.start.path = Some("/marked:/usr/bin:/bin".into());
    let mut command = hosted.command();
    command
        .env("TMUX", "/tmp/nowhere,1,0")
        .env("INVOCATION_ID", "i")
        .env("JOURNAL_STREAM", "1:2")
        .env("CLAUDE_CODE_RESUME_INTERRUPTED_TURN", "1")
        .env("MARK", "1");
    let host = hosted.launch_with(command);
    let (mut client, _) = host.connect(0).await;
    let env = lines(&until_end(&mut client).await, Entry::Out);
    for gone in [
        "TMUX=",
        "INVOCATION_ID=",
        "JOURNAL_STREAM=",
        "CLAUDE_CODE_RESUME_INTERRUPTED_TURN=",
    ] {
        assert!(!env.iter().any(|line| line.starts_with(gone)), "{gone}");
    }
    assert!(env.contains(&"MARK=1".to_owned()));
    assert!(env.contains(&"PATH=/marked:/usr/bin:/bin".to_owned()));
}

#[tokio::test]
async fn variables_for_the_tool_reach_only_the_tool() {
    let mut hosted = Hosted::new("printf '%s' \"$EXTRA\" > extra; echo \"$MARK\"; sleep 300");
    hosted.start.prepare = vec!["echo \"$MARK/${EXTRA-unset}\"".into()];
    hosted.start.environment = vec![
        ("MARK".into(), "2".into()),
        ("EXTRA".into(), "a 'b'\nc".into()),
    ];
    let mut command = hosted.command();
    command.env("MARK", "1");
    let host = hosted.launch_with(command);
    let (mut client, _) = host.connect(0).await;
    let seen = until(&mut client, |got| got.entry == Entry::Out).await;
    assert_eq!(lines(&seen, Entry::Prep), ["1/unset"]);
    assert_eq!(lines(&seen, Entry::Out), ["2"]);
    let extra = std::fs::read_to_string(hosted.file("extra")).expect("extra");
    assert_eq!(extra, "a 'b'\nc");
    let tool = seen.iter().find_map(|got| match got.entry {
        Entry::Started { pid } => Some(pid as i32),
        _ => None,
    });
    for (pid, file) in [
        (host.pid(), "cmdline"),
        (host.pid(), "environ"),
        (tool.expect("started"), "cmdline"),
    ] {
        let said = std::fs::read(format!("/proc/{pid}/{file}")).expect("read");
        let said = String::from_utf8_lossy(&said);
        assert!(!said.contains("a 'b'"), "{file} of {pid}");
    }
}

#[tokio::test]
async fn the_start_file_is_private_and_gone() {
    let hosted = Hosted::new("echo secret-words; sleep 300");
    hosted.write_start_file();
    let mode = std::fs::metadata(hosted.start_file())
        .expect("start file")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    std::fs::remove_file(hosted.start_file()).expect("remove");

    let host = hosted.launch();
    assert!(!hosted.start_file().exists());
    let args = std::fs::read(format!("/proc/{}/cmdline", host.pid())).expect("cmdline");
    let args = String::from_utf8_lossy(&args);
    let folder = hosted.start.folder.display().to_string();
    for hidden in [folder.as_str(), "secret-words", "sleep 300"] {
        assert!(!args.contains(hidden), "{args}");
    }
    let socket = std::fs::metadata(host.socket()).expect("socket");
    assert_eq!(socket.permissions().mode() & 0o777, 0o600);
    let folder = std::fs::metadata(&hosted.daemon.paths.agent_sockets).expect("folder");
    assert_eq!(folder.permissions().mode() & 0o777, 0o700);

    let missing = Hosted::new("true").command().output().expect("run");
    assert_eq!(missing.status.code(), Some(1));
    let said = String::from_utf8_lossy(&missing.stderr);
    assert_eq!(said.lines().count(), 1, "{said}");
}

/// Connects, and returns the pid of the running tool.
async fn started(host: &Host) -> (HostClient, i32) {
    let (mut client, _) = host.connect(0).await;
    let first = next(&mut client).await;
    let Entry::Started { pid } = first.entry else {
        panic!("{:?}", first.entry);
    };
    (client, pid as i32)
}

#[tokio::test]
async fn sigterm_ends_the_tool_too() {
    let hosted = Hosted::new("trap '' TERM; echo ready; sleep 300");
    let mut host = hosted.launch();
    let (mut client, tool) = started(&host).await;
    until(&mut client, |got| text(got) == "ready").await;
    let pid = nix::unistd::Pid::from_raw(host.pid());
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGTERM).expect("signal the host");
    gone(tool).await;
    assert!(host.exits().await.success());
    assert!(!host.socket().exists());
}

#[tokio::test]
async fn owner_gone_ends_everything() {
    let owner = std::process::Command::new("sleep")
        .arg("300")
        .spawn()
        .expect("owner");
    let mut owner = support::ChildGuard(owner);
    let hosted = Hosted::new("sleep 300");
    let mut command = hosted.command();
    command.env("DEVBOX_TEST_OWNER", owner.0.id().to_string());
    let mut host = hosted.launch_with(command);
    let (_client, tool) = started(&host).await;
    owner.0.kill().expect("kill the owner");
    owner.0.wait().expect("reap the owner");
    assert!(host.exits().await.success());
    gone(tool).await;
}

#[tokio::test]
async fn a_long_line_is_named() {
    let hosted =
        Hosted::new("echo before; head -c 17825792 /dev/zero | tr '\\0' x; echo; echo after");
    let host = hosted.launch();
    let (mut client, _) = host.connect(0).await;
    let seen = until_end(&mut client).await;
    let got: Vec<(Entry, String)> = seen[1..seen.len() - 1]
        .iter()
        .map(|got| (got.entry.clone(), text(got)))
        .collect();
    let long = Entry::TooLong {
        stream: Stream::Out,
        bytes: 17_825_792,
    };
    assert_eq!(
        got,
        [
            (Entry::Out, "before".into()),
            (long, String::new()),
            (Entry::Out, "after".into()),
        ]
    );
}
