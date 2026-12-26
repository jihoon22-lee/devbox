use super::quote::quote;
use devbox_core::{Db, Env, Instance, Paths};
use devbox_observe::{
    LogQuote, LogSource, LogStream, ObserveError, QuoteLine, QuoteLogs, QuoteTitle,
};
use devbox_protocol::Fail;
use devbox_secrets::{SecretsService, SetSecret, crypto::Key};

const SECRET: &str = "owned-quote-value";
const TIME: &str = "2026-12-24 05:03:14 UTC";

struct Store {
    _home: tempfile::TempDir,
    open: SecretsService,
    /// The same store in a daemon that was not given the key.
    locked: SecretsService,
}
async fn store(values: &[&str]) -> Store {
    struct Home(String);
    impl Env for Home {
        fn var(&self, key: &str) -> Option<String> {
            (key == "HOME").then(|| self.0.clone())
        }
        fn uid(&self) -> u32 {
            1000
        }
    }
    let home = tempfile::tempdir().expect("owned fixture home");
    let paths = Paths::resolve(
        Instance::parse("test-quote").expect("fixture instance"),
        &Home(home.path().display().to_string()),
    )
    .expect("fixture paths");
    paths.ensure_dirs().expect("fixture folders");
    let db = Db::open(
        &paths.db_path,
        &paths.backups_dir,
        "test",
        devbox_secrets::MIGRATIONS,
    )
    .expect("fixture database");
    let locked = SecretsService::new(db.clone(), paths.clone());
    let open = SecretsService::with_key(db, paths, Key::from_bytes([6; 32]))
        .await
        .expect("fixture key");
    for (at, value) in values.iter().enumerate() {
        let name = format!("VALUE_{at}");
        let value = (*value).to_owned();
        open.set(SetSecret { name, value })
            .await
            .expect("fixture value");
    }
    Store {
        _home: home,
        open,
        locked,
    }
}

fn web() -> LogSource {
    LogSource::Run {
        attempt_id: None,
        run_id: "run-1".into(),
    }
}
fn db() -> LogSource {
    LogSource::Container {
        id: "app-db-1".into(),
    }
}
fn line(source: LogSource, text: &str) -> QuoteLine {
    QuoteLine {
        source,
        at: TIME.into(),
        stream: LogStream::Stdout,
        text: text.into(),
    }
}
fn request(lines: Vec<QuoteLine>) -> QuoteLogs {
    let title = |source, title: &str| QuoteTitle {
        source,
        title: title.into(),
    };
    QuoteLogs {
        lines,
        titles: vec![title(web(), "web 실행"), title(db(), "컨테이너 app-db-1")],
        skipped: 0,
    }
}
async fn quoted(store: &Store, lines: Vec<QuoteLine>) -> LogQuote {
    quote(&store.open, request(lines)).await.expect("quote")
}
async fn refused(store: &Store, request: QuoteLogs) -> ObserveError {
    match quote(&store.open, request).await.err() {
        Some(Fail::Domain(error)) => error,
        _ => panic!("the request must be refused"),
    }
}
/// The quoted lines without their time and stream.
fn texts(quote: &LogQuote) -> Vec<&str> {
    let prefix = format!("> {TIME} stdout ");
    quote
        .text
        .lines()
        .filter_map(|line| line.strip_prefix(&prefix))
        .collect()
}

#[tokio::test]
async fn the_text_is_exactly_what_the_screen_will_show() {
    let store = store(&[SECRET]).await;
    let mut first = line(web(), "listening on 3000");
    first.at = "2026-12-24 05:03:13 UTC".into();
    let mut second = line(web(), &format!("token={SECRET}"));
    second.stream = LogStream::Stderr;
    let mut request = request(vec![first, second, line(db(), "ready")]);
    request.skipped = 37;
    let quote = quote(&store.open, request).await.expect("quote");
    assert_eq!(
        quote.text,
        "[앞의 37줄을 뺐습니다]
출처: web 실행
> 2026-12-24 05:03:13 UTC stdout listening on 3000
> 2026-12-24 05:03:14 UTC stderr token=[REDACTED]

출처: 컨테이너 app-db-1
> 2026-12-24 05:03:14 UTC stdout ready"
    );
    assert_eq!((quote.lines, quote.omitted, quote.masked), (3, 37, 1));
}

#[tokio::test]
async fn a_key_with_lines_of_another_source_between_is_masked() {
    let store = store(&["one\ntwo\nthree"]).await;
    let lines = [
        (web(), "before"),
        (web(), "key: -----BEGIN RSA PRIVATE KEY-----"),
        (db(), "ready"),
        (web(), "MIIEowIBAAKCAQEA"),
        (web(), ""),
        (db(), "steady"),
        (web(), "-----END RSA PRIVATE KEY----- loaded"),
        (web(), "value one"),
        (db(), "go"),
        (web(), "two"),
        (web(), "three"),
        (web(), ""),
        (web(), "after"),
    ];
    let lines = lines.map(|(source, text)| line(source, text)).into();
    let quote = quoted(&store, lines).await;
    assert_eq!(
        texts(&quote),
        [
            "before",
            "key: [REDACTED]",
            "ready",
            "steady",
            " loaded",
            "value [REDACTED]",
            "go",
            "",
            "after"
        ]
    );
    assert_eq!((quote.lines, quote.omitted, quote.masked), (9, 0, 2));
    // The two lines of the database are one block: the line between them is gone.
    assert_eq!(quote.text.matches("출처: 컨테이너 app-db-1").count(), 2);
}

#[tokio::test]
async fn a_secret_that_ends_with_its_line_is_masked_in_the_last_line_too() {
    let store = store(&["short\n"]).await;
    let lines = vec![line(web(), "a short"), line(web(), "b short")];
    let quote = quoted(&store, lines).await;
    assert_eq!(texts(&quote), ["a [REDACTED]", "b [REDACTED]"]);
}

#[tokio::test]
async fn a_value_a_program_escaped_is_masked_in_lines_and_titles() {
    let store = store(&["p@ss/w&rd"]).await;
    let lines = [
        r#"{"password":"p@ss\/w\u0026rd"}"#,
        "GET /login?password=p%40ss%2Fw%26rd&next=%2F",
    ];
    let mut request = request(lines.map(|text| line(web(), text)).into());
    request.titles[0].title = "/logs/p%40ss%2fw%26rd.log".into();
    let quote = quote(&store.open, request).await.expect("quote");
    assert_eq!(
        texts(&quote),
        [
            r#"{"password":"[REDACTED]"}"#,
            "GET /login?password=[REDACTED]&next=%2F"
        ]
    );
    assert!(quote.text.starts_with("출처: /logs/[REDACTED].log\n"));
    assert_eq!(quote.masked, 3);
}

#[tokio::test]
async fn long_lines_are_cut_after_masking() {
    let store = store(&[SECRET]).await;
    let limit = 4 * 1024;
    // The value begins before the limit and ends behind it, by each number of its bytes.
    for inside in 1..SECRET.len() {
        let front = "가".repeat(100) + &"a".repeat(limit - 300 - inside);
        let text = format!("{front}{SECRET} {}", "b".repeat(limit));
        let quote = quoted(&store, vec![line(web(), &text)]).await;
        let [shown] = texts(&quote)[..] else {
            panic!("one line");
        };
        let shown = shown.strip_suffix(" …[줄 잘림]").expect("a cut line");
        assert!(shown.len() <= limit);
        let after = shown.strip_prefix(&front).expect("the front stays");
        assert!(
            after.is_empty() || after.starts_with("[REDACTED]"),
            "{after}"
        );
        assert_eq!(quote.masked, u32::from(!after.is_empty()));
    }
    // A character on the limit is left out whole; a line of just the limit is not cut.
    let quote = quoted(&store, vec![line(web(), &"가".repeat(limit))]).await;
    let whole = "가".repeat(limit / 3);
    assert_eq!(texts(&quote), [format!("{whole} …[줄 잘림]")]);
    let just = "c".repeat(limit);
    let quote = quoted(&store, vec![line(web(), &just)]).await;
    assert_eq!(texts(&quote), [just]);
}

#[tokio::test]
async fn the_last_lines_are_kept() {
    let store = store(&[]).await;
    let numbered = |at: usize| {
        let source = if at.is_multiple_of(7) { db() } else { web() };
        line(source, &format!("{at:03} {}", "x".repeat(1020)))
    };
    let lines: Vec<_> = (0..200).map(numbered).collect();
    let some = quoted(&store, lines.clone()).await;
    let room = 32 * 1024 - some.text.len();
    assert!(room < 1200, "one more line would have fitted: {room}");
    assert_eq!(some.lines + some.omitted, 200);
    assert_eq!(texts(&some).len(), some.lines as usize);
    assert!(texts(&some).last().expect("a line").starts_with("199 "));
    let omitted = format!("[앞의 {}줄을 뺐습니다]\n출처: ", some.omitted);
    assert!(some.text.starts_with(&omitted));

    // What the app left out before is counted with it.
    let mut later = request(lines);
    later.skipped = 100;
    let later = quote(&store.open, later).await.expect("quote");
    assert_eq!(later.lines + later.omitted, 300);
}

#[tokio::test]
async fn titles_are_masked_and_short() {
    let store = store(&[SECRET]).await;
    let mut long = request(vec![line(web(), "one"), line(db(), "two")]);
    long.titles[0].title = format!("/logs/{SECRET}.log");
    long.titles[1].title = format!("{}{SECRET}", "가".repeat(195));
    let quote = quote(&store.open, long).await.expect("quote");
    let titles: Vec<_> = quote
        .text
        .lines()
        .filter_map(|line| line.strip_prefix("출처: "))
        .collect();
    assert_eq!(titles, ["/logs/[REDACTED].log", &"가".repeat(195)]);
    assert_eq!(quote.masked, 1);
}

#[tokio::test]
async fn two_hundred_and_one_lines_are_refused() {
    let store = store(&[]).await;
    let lines = |count: usize, text: &str| request(vec![line(web(), text); count]);
    assert_eq!(quoted(&store, lines(200, "x").lines).await.lines, 200);
    assert_eq!(
        refused(&store, lines(201, "x")).await,
        ObserveError::LimitExceeded
    );
    let half = "x".repeat(128 * 1024);
    assert_eq!(quoted(&store, lines(2, &half).lines).await.lines, 2);
    let mut over = lines(2, &half);
    over.lines.push(line(web(), "x"));
    assert_eq!(refused(&store, over).await, ObserveError::LimitExceeded);
}

#[tokio::test]
async fn control_characters_are_refused() {
    let store = store(&[SECRET]).await;
    let (head, tail) = SECRET.split_at(5);
    for split in [
        "\0",
        "\u{1b}[31m",
        "\u{1b}[0m",
        "\r",
        "\n",
        "\u{7f}",
        "\u{9b}",
    ] {
        let text = format!("{head}{split}{tail}");
        let in_text = request(vec![line(web(), &text)]);
        let mut in_time = request(vec![line(web(), "x")]);
        in_time.lines[0].at = text.clone();
        let mut in_title = request(vec![line(web(), "x")]);
        in_title.titles[0].title = text;
        for request in [in_text, in_time, in_title] {
            assert_eq!(refused(&store, request).await, ObserveError::InvalidInput);
        }
    }
    let quote = quoted(&store, vec![line(web(), "a\tb")]).await;
    assert_eq!(texts(&quote), ["a\tb"]);
}

#[tokio::test]
async fn a_long_time_and_a_source_without_a_title_are_refused() {
    let store = store(&[]).await;
    let mut time = request(vec![line(web(), "x")]);
    time.lines[0].at = "시".repeat(40);
    assert!(quote(&store.open, time).await.is_ok());
    let mut time = request(vec![line(web(), "x")]);
    time.lines[0].at = "시".repeat(41);
    assert_eq!(refused(&store, time).await, ObserveError::InvalidInput);
    let mut untitled = request(vec![line(web(), "x"), line(db(), "y")]);
    untitled.titles.pop();
    assert_eq!(refused(&store, untitled).await, ObserveError::InvalidInput);
    let mut twice = request(vec![line(web(), "x")]);
    twice.titles[1].source = web();
    assert_eq!(refused(&store, twice).await, ObserveError::InvalidInput);
}

#[tokio::test]
async fn a_store_that_cannot_be_read_gives_no_quote() {
    let store = store(&[SECRET]).await;
    let ask = || quote(&store.locked, request(vec![line(web(), "plain")]));
    assert!(matches!(
        ask().await.err(),
        Some(Fail::Domain(ObserveError::SecretsLocked))
    ));
    // The database has a key, the key folder has none.
    store.locked.status().await.expect("status");
    assert!(matches!(
        ask().await.err(),
        Some(Fail::Domain(ObserveError::SecretKeyMismatch))
    ));
    for at in 0..5 {
        store
            .open
            .set(SetSecret {
                name: format!("LARGE_{at}"),
                value: "v".repeat(256 * 1024),
            })
            .await
            .expect("fixture value");
    }
    let error = quote(&store.open, request(vec![line(web(), "plain")])).await;
    let Some(Fail::Internal(message)) = error.err() else {
        panic!("a store that cannot be searched is an internal failure");
    };
    assert_eq!(message, "mask a log quote");
}

#[tokio::test]
async fn review_marker_inside_secret_in_title_and_body() {
    let value = "left[REDACTED]right";
    let store = store(&[value, "REDACTED"]).await;
    let mut p = request(vec![line(web(), value)]);
    p.titles[0].title = value.into();
    let result = quote(&store.open, p).await.expect("quote");
    assert_eq!(texts(&result), ["[REDACTED]"]);
    assert!(result.text.starts_with("출처: [REDACTED]\n"));
}

#[tokio::test]
async fn look_marker_and_two_attempts_share_one_masked_run_title() {
    let store = store(&[SECRET]).await;
    let source = |attempt: &str| LogSource::Run {
        run_id: "run-1".into(),
        attempt_id: Some(attempt.into()),
    };
    let mut marker = line(web(), &devbox_core::run_log::attempt_marker("first"));
    marker.stream = LogStream::System;
    let mut p = request(vec![
        marker,
        line(source("first"), SECRET),
        line(source("second"), "ready"),
    ]);
    p.titles.truncate(1);
    p.titles[0].source = source("first");
    let result = quote(&store.open, p)
        .await
        .expect("one run across attempts");
    assert_eq!(result.lines, 3);
    assert_eq!(result.masked, 1);
    assert!(!result.text.contains(SECRET));
    assert!(result.text.contains("ready"));
}
