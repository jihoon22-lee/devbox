mod support;
use devbox_cli::client::Client;
use devbox_observe::{LogLine, LogSource, SearchLogs, SearchResult};
use devbox_protocol::{
    message::ClientKind,
    stream::STREAM_WINDOW,
    system::{Ping, PingParams},
};
use std::{io::Write, sync::Arc, time::Duration};
use support::{bounded, read_credit};

struct Fixture {
    daemon: support::TestDaemon,
    services: Arc<devbox_cli::daemon::state::Services>,
    cancel: tokio_util::sync::CancellationToken,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
    client: Client,
}
impl Fixture {
    async fn start() -> Self {
        let daemon = support::TestDaemon::fixture();
        let services = devbox_cli::daemon::build_services(daemon.paths.clone()).expect("services");
        let listener = tokio::net::UnixListener::bind(&daemon.socket).expect("socket");
        let cancel = tokio_util::sync::CancellationToken::new();
        let task = tokio::spawn(devbox_cli::daemon::server::serve(
            listener,
            services.clone(),
            cancel.clone(),
        ));
        let client = bounded(Client::connect(
            &daemon.socket,
            ClientKind::Test,
            &daemon.instance,
        ))
        .await
        .expect("client");
        Self {
            daemon,
            services,
            cancel,
            task,
            client,
        }
    }
    fn file(&self, name: &str, data: &[u8]) -> std::path::PathBuf {
        let vault = self.daemon.home.path().join("notes");
        std::fs::create_dir_all(&vault).expect("fixture result");
        let file = vault.join(name);
        std::fs::write(&file, data).expect("fixture result");
        file
    }
    async fn stop(self) {
        self.cancel.cancel();
        bounded(self.task)
            .await
            .expect("fixture result")
            .expect("fixture result");
    }
}
#[tokio::test]
async fn slow_client_pauses_reading_not_the_daemon() {
    let fixture = Fixture::start().await;
    let path = fixture.file(
        "large.log",
        &("x".repeat(100 * 1024) + "\n").repeat(100).into_bytes(),
    );
    let stream = bounded(fixture.client.open_stream(
        "logs.open",
        serde_json::json!({"sources":[{"kind":"file","path":path}],"from":{"offset":0}}),
    ))
    .await
    .expect("open must return without credit");
    let initial = read_credit(&stream, STREAM_WINDOW).await;
    let first = fixture.services.observe.file_bytes_read();
    assert!(
        first > 256 * 1024 && first <= (256 + 108) * 1024,
        "prefetch includes the initial 256KiB credit window plus one head and 8KiB chunk: {first}"
    );
    bounded(fixture.client.call::<Ping>(&PingParams {}))
        .await
        .expect("ping while credit is zero");
    assert!(
        stream
            .read_available(Duration::from_millis(40))
            .await
            .is_empty()
    );
    assert_eq!(
        fixture.services.observe.file_bytes_read(),
        first,
        "zero credit stops file consumption"
    );
    let mut line = initial
        .rsplit(|b| *b == b'\n')
        .next()
        .expect("partial row")
        .to_vec();
    assert!(!line.is_empty(), "the initial window splits a log row");
    stream
        .credit(STREAM_WINDOW)
        .await
        .expect("replenish credit");
    line.extend(read_credit(&stream, STREAM_WINDOW).await);
    assert!(
        fixture.services.observe.file_bytes_read() > first,
        "credit resumes file consumption"
    );
    let row: LogLine =
        serde_json::from_slice(line.split(|b| *b == b'\n').next().expect("fixture value"))
            .expect("JSONL across 64KiB transport chunks");
    assert_eq!(row.text.len(), 100 * 1024);
    stream.close().await.expect("fixture result");
    bounded(fixture.client.call::<Ping>(&PingParams {}))
        .await
        .expect("fixture result");
    fixture.stop().await;
}
#[tokio::test]
async fn file_tail_append_search_and_close_use_actual_rpc() {
    let fixture = Fixture::start().await;
    let path = fixture.file("tail.log", b"old\n");
    let source = LogSource::File {
        path: path.display().to_string(),
    };
    let stream = bounded(fixture.client.open_stream(
        "logs.open",
        serde_json::json!({"sources":[source],"from":"tail"}),
    ))
    .await
    .expect("fixture result");
    stream.credit(256 * 1024).await.expect("fixture result");
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .expect("fixture result")
        .write_all(b"new\n")
        .expect("fixture result");
    let bytes = stream.read_until(b"\n", Duration::from_secs(2)).await;
    let row: LogLine = serde_json::from_slice(&bytes).expect("fixture result");
    assert_eq!(row.text, "new");
    let page: SearchResult = bounded(fixture.client.call::<devbox_observe::LogsSearch>(
        &SearchLogs {
            sources: vec![source],
            query: "".into(),
            regex: false,
            before: None,
            limit: 1,
        },
    ))
    .await
    .expect("fixture result");
    assert_eq!(page.items[0].text, "new");
    assert!(page.next_cursor.is_some());
    stream.close().await.expect("fixture result");
    fixture.stop().await;
}
#[tokio::test]
async fn rpc_rejects_outside_symlink_invalid_regex_and_unknown_run() {
    let fixture = Fixture::start().await;
    let inside = fixture.file("inside.log", b"ok\n");
    let outside = fixture.daemon.home.path().join("outside.log");
    std::fs::write(&outside, "private").expect("fixture result");
    let link = inside.with_file_name("outside-link");
    std::os::unix::fs::symlink(outside, &link).expect("fixture result");
    for (source, regex, query, code) in [
        (
            serde_json::json!({"kind":"file","path":link}),
            false,
            "",
            "observe.file_outside_roots",
        ),
        (
            serde_json::json!({"kind":"file","path":inside}),
            true,
            "[",
            "observe.invalid_regex",
        ),
        (
            serde_json::json!({"kind":"run","runId":"../../outside"}),
            false,
            "",
            "observe.run_not_found",
        ),
    ] {
        let error = fixture
            .client
            .raw_call(
                "logs.search",
                serde_json::json!({"sources":[source],"query":query,"regex":regex,"limit":1}),
                None,
            )
            .await
            .expect_err("expected failure");
        assert!(format!("{error:?}").contains(code), "{error:?}");
    }
    fixture.stop().await;
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn recorded_run_stdout_stderr_are_streamed_and_searched() {
    use devbox_runtime::{RunState, SaveTo};
    use support::runtime::{RuntimeFixture, task};
    let fixture = RuntimeFixture::new();
    let client = fixture.daemon.client().await;
    let project = fixture.project(&client).await;
    fixture
        .define(
            &client,
            &project,
            task("logs", "printf 'task7-out\\n'; printf 'task7-err\\n' >&2"),
            SaveTo::ThisPc,
        )
        .await;
    let started = fixture.start(&client, &project, "logs").await;
    let run = fixture
        .wait(
            &client,
            &project,
            &started.id,
            RunState::Exited,
            Duration::from_secs(5),
        )
        .await;
    let source = LogSource::Run {
        attempt_id: None,
        run_id: run.id,
    };
    let page = bounded(client.call::<devbox_observe::LogsSearch>(&SearchLogs {
        sources: vec![source.clone()],
        query: "task7-".into(),
        regex: false,
        before: None,
        limit: 256,
    }))
    .await
    .expect("fixture result");
    assert_eq!(page.items.len(), 2);
    assert!(
        page.items
            .iter()
            .any(|l| l.text == "task7-out" && l.stream == devbox_observe::LogStream::Stdout)
    );
    assert!(
        page.items
            .iter()
            .any(|l| l.text == "task7-err" && l.stream == devbox_observe::LogStream::Stderr)
    );
    let stream = bounded(client.open_stream(
        "logs.open",
        serde_json::json!({"sources":[source],"from":{"offset":0}}),
    ))
    .await
    .expect("fixture result");
    let bytes = stream.read_available(Duration::from_millis(150)).await;
    let rows: Vec<LogLine> = bytes
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice(line).expect("fixture result"))
        .collect();
    assert_eq!(rows.len(), 3);
    assert!(
        rows.iter()
            .any(|l| l.stream == devbox_observe::LogStream::System
                && devbox_core::run_log::parse_attempt_marker(&l.text).is_some())
    );
    assert!(
        rows.iter()
            .any(|l| l.text == "task7-out" && l.stream == devbox_observe::LogStream::Stdout)
    );
    assert!(
        rows.iter()
            .any(|l| l.text == "task7-err" && l.stream == devbox_observe::LogStream::Stderr)
    );
    stream.close().await.expect("fixture result");
}

#[tokio::test]
async fn nothing_of_a_quote_reaches_the_daemon_log() {
    use devbox_secrets::{SecretsService, SetSecret, crypto::Key};
    use serde_json::json;
    const NAME: &str = "OWNED_QUOTE_NAME";
    const VALUE: &str = "owned-quote-value";
    let mut daemon = support::TestDaemon::fixture();
    daemon.paths.ensure_dirs().expect("owned folders");
    let key = [7; 32];
    {
        // Stored before the daemon starts, so that it begins without the key.
        let paths = daemon.paths.clone();
        let migrations = devbox_secrets::MIGRATIONS;
        let db = devbox_core::Db::open(&paths.db_path, &paths.backups_dir, "test", migrations)
            .expect("owned database");
        let store = SecretsService::with_key(db, paths, Key::from_bytes(key))
            .await
            .expect("owned key");
        let (name, value) = (NAME.into(), VALUE.into());
        store
            .set(SetSecret { name, value })
            .await
            .expect("owned value");
    }
    daemon.extra_env.push(("RUST_LOG".into(), "trace".into()));
    daemon.launch();
    let client = daemon.client().await;
    let source = json!({"kind":"file","path":"/var/log/owned-quote-path"});
    let line =
        |text: &str, at: &str| json!({"source":source,"at":at,"stream":"stdout","text":text});
    let text = format!("owned-quote-line {VALUE}");
    let request = |lines: Vec<serde_json::Value>| {
        let titles = [json!({"source":source,"title":format!("owned-quote-title {VALUE}")})];
        json!({"lines":lines,"titles":titles,"skipped":0})
    };
    let good = request(vec![line(&text, "10:00")]);
    let mut untitled = good.clone();
    untitled["titles"][0]["source"]["path"] = "/var/log/owned-quote-other".into();
    let mut malformed = good.clone();
    malformed["lines"] = text.clone().into();
    let ask = |request: &serde_json::Value| {
        let call = client.raw_call("logs.quote", request.clone(), None);
        async move { bounded(call).await.map_err(|error| format!("{error:?}")) }
    };

    let mut answers = vec![(ask(&good).await, "secrets.key_mismatch")];
    let app = bounded(Client::connect(
        &daemon.socket,
        ClientKind::App,
        &daemon.instance,
    ))
    .await
    .expect("native client");
    let unlock = devbox_protocol::secrets::Unlock { key: key.into() };
    app.raw_call("secrets.unlock", &unlock, None)
        .await
        .expect("unlock");
    let quote = ask(&good).await.expect("quote");
    assert!(quote.contains("owned-quote-line [REDACTED]") && !quote.contains(VALUE));
    for (request, code) in [
        (
            request(vec![line(&text, "10:00"); 201]),
            "observe.limit_exceeded",
        ),
        (
            request(vec![line(&format!("{text}\0"), "10:00")]),
            "observe.invalid_input",
        ),
        (
            request(vec![line(&text, &VALUE.repeat(3))]),
            "observe.invalid_input",
        ),
        (untitled, "observe.invalid_input"),
        (malformed, "invalid_params"),
    ] {
        answers.push((ask(&request).await, code));
    }
    for at in 0..4 {
        let (name, value) = (format!("LARGE_{at}"), "v".repeat(256 * 1024));
        client
            .call::<devbox_secrets::Set>(&SetSecret { name, value })
            .await
            .expect("owned large value");
    }
    answers.push((ask(&good).await, "internal"));
    for (answer, code) in answers {
        let error = answer.expect_err(code);
        assert!(error.contains(code), "{code}: {error}");
        assert!(!error.contains("owned-quote"), "{error}");
    }

    daemon.stop();
    let mut logs = std::fs::read_to_string(daemon.home.path().join("stderr.log")).expect("log");
    for file in std::fs::read_dir(&daemon.paths.log_dir).expect("log folder") {
        logs += &std::fs::read_to_string(file.expect("log file").path()).expect("log file");
    }
    assert!(logs.contains("mask a log quote"), "the log is written");
    for private in ["owned-quote", NAME, "LARGE_"] {
        let line = logs.lines().find(|line| line.contains(private));
        assert_eq!(line, None, "{private}");
    }
}
