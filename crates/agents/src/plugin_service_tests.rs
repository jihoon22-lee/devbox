//! Reports from the opencode plugin through the service, without a pane or a real CLI.
use super::*;
use devbox_protocol::Topic;

/// One plugin report, the way `devbox agent event --from opencode <payload>` delivers it from
/// the task's current launch.
async fn report(f: &Fixture, payload: &str) -> Done {
    let params = AgentEventParams {
        agent_id: "a".into(),
        launch_id: f.current_launch("a").await,
        source: HookSource::Opencode,
        payload: payload.into(),
        code: None,
    };
    f.svc.event(params).await.expect("owned plugin report")
}
const NEEDS_BASH: &str = r#"{"v":1,"event":"needsInput","message":"bash"}"#;
const RESOLVED: &str = r#"{"v":1,"event":"inputResolved"}"#;

#[test]
fn attention_from_previous_daemons_has_no_occurrence_time() {
    let notice: crate::model::AgentsAttention =
        serde_json::from_str(r#"{"id":"a","state":"waiting","message":"approve"}"#)
            .expect("legacy attention");
    assert_eq!(notice.at_ms, None);
    assert_eq!(notice.seq, None);
}

#[tokio::test]
async fn an_opencode_permission_wait_ends_when_the_plugin_resolves_it() {
    let f = Fixture::new().await;
    report(&f, r#"{"v":1,"event":"working","sessionId":"ses_root"}"#).await;
    report(&f, NEEDS_BASH).await;
    let waiting = f.svc.get("a").await.expect("waiting task");
    assert_eq!(waiting.state, AgentState::Waiting);
    assert_eq!(waiting.session_id.as_deref(), Some("ses_root"));
    assert_eq!(
        waiting.attention.expect("attention").message,
        "opencode 승인 요청: bash"
    );
    // The plugin pairs requests and replies itself: no Claude approval is recorded.
    assert!(!f.svc.approvals.has_pending("a"));
    report(&f, RESOLVED).await;
    assert_eq!(f.state().await, AgentState::Running);
    report(&f, r#"{"v":1,"event":"idle"}"#).await;
    assert_eq!(f.state().await, AgentState::Idle);
}

#[tokio::test]
async fn a_wait_shown_again_after_an_answer_changes_its_copy_without_a_second_notice() {
    let f = Fixture::new().await;
    report(&f, r#"{"v":1,"event":"working","sessionId":"ses_root"}"#).await;
    let mut changed = f.svc.hub.subscribe(crate::AgentsChangedTopic::NAME);
    let mut attention = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
    let quiet = std::time::Duration::from_millis(20);
    let bash = r#"{"v":1,"event":"needsInput","kind":"permission","message":"bash"}"#;
    let which = r#"{"v":1,"event":"needsInput","kind":"question","message":"Which option?"}"#;
    // A permission is asked: the task starts waiting, and that is the one notice.
    report(&f, bash).await;
    match attention.recv().await {
        Some(devbox_core::HubMessage::Event { payload, .. }) => {
            assert!(payload.contains("opencode 승인 요청: bash"), "{payload}");
            let saved = f.svc.get("a").await.expect("waiting task");
            let at_ms = saved.attention.expect("persisted notice").at_ms;
            let event: crate::model::AgentsAttention =
                serde_json::from_str(&payload).expect("attention event");
            assert_eq!(event.at_ms, Some(at_ms));
            assert_eq!(event.seq, Some(saved.activity_seq));
        }
        other => panic!("{other:?}"),
    }
    assert!(changed.recv().await.is_some());
    // A question is asked, then answered while the permission stays open, so the plugin shows
    // the permission again. The copy follows each time; nothing notifies again.
    for (payload, copy) in [
        (which, "opencode 질문: Which option?"),
        (bash, "opencode 승인 요청: bash"),
    ] {
        report(&f, payload).await;
        let task = f.svc.get("a").await.expect("waiting task");
        assert_eq!(task.state, AgentState::Waiting);
        assert_eq!(task.attention.expect("attention").message, copy);
        assert!(changed.recv().await.is_some(), "{copy}");
        assert!(
            tokio::time::timeout(quiet, attention.recv()).await.is_err(),
            "{copy}"
        );
    }
    // The wait already shown, sent again, writes nothing.
    let revision = f.svc.db.rev();
    report(&f, bash).await;
    assert_eq!(f.svc.db.rev(), revision);
    assert!(tokio::time::timeout(quiet, changed.recv()).await.is_err());
    report(&f, RESOLVED).await;
    assert_eq!(f.state().await, AgentState::Running);
    assert!(tokio::time::timeout(quiet, attention.recv()).await.is_err());
}

#[tokio::test]
async fn a_plugin_resume_outside_a_wait_neither_writes_nor_publishes() {
    let f = Fixture::new().await;
    let mut changed = f.svc.hub.subscribe(crate::AgentsChangedTopic::NAME);
    let mut attention = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
    for idle in [false, true] {
        if idle {
            report(&f, r#"{"v":1,"event":"idle"}"#).await;
            assert_eq!(f.state().await, AgentState::Idle);
            assert!(changed.recv().await.is_some() && attention.recv().await.is_some());
        }
        let before = f.svc.get("a").await.expect("task");
        let revision = f.svc.db.rev();
        // Another connection holds the write lock, so a write transaction would wait 5 s.
        let lock = rusqlite::Connection::open(&f.svc.paths.db_path).expect("owned database");
        lock.execute_batch("BEGIN IMMEDIATE")
            .expect("owned write lock");
        let resumed = tokio::time::timeout(std::time::Duration::from_secs(1), report(&f, RESOLVED))
            .await
            .expect("no write transaction");
        lock.execute_batch("ROLLBACK").expect("owned write lock");
        assert_eq!(resumed.rev, revision.to_string(), "idle={idle}");
        assert_eq!(f.svc.db.rev(), revision);
        assert_eq!(f.svc.get("a").await.expect("unchanged task"), before);
        let quiet = std::time::Duration::from_millis(20);
        assert!(tokio::time::timeout(quiet, changed.recv()).await.is_err());
        assert!(tokio::time::timeout(quiet, attention.recv()).await.is_err());
    }
}

/// Makes every lookup's `fixture-bin/agent-cli` play opencode: it notes each exported session
/// in `calls` and prints the recorded export, or fails while a `fail` file exists.
#[cfg(unix)]
pub(super) fn fake_opencode(f: &Fixture) {
    fs::create_dir_all(&f.workdir).expect("owned workdir");
    let home = f.root.path();
    let export = include_str!("../tests/fixtures/opencode-1.19.3/export.json")
        .replace("/tmp/devbox-opencode-fixture/repo", &f.workdir);
    fs::write(home.join("export.json"), export).expect("owned export");
    let path = |name: &str| crate::plan::sh_quote(&home.join(name).to_string_lossy());
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$3\" >> {calls}\nif [ -e {fail} ]; then exit 1; fi\ncat {export}\n",
        calls = path("calls"),
        fail = path("fail"),
        export = path("export.json"),
    );
    let cli = home.join("fixture-bin/agent-cli");
    devbox_test_support::write_executable(&cli, &script);
}

/// Makes task `a` an opencode task of `session`.
#[cfg(unix)]
pub(super) async fn opencode_session(f: &Fixture, session: &'static str) {
    f.svc
        .update("a", move |t| {
            t.profile = "opencode".into();
            t.session_id = Some(session.into());
            true
        })
        .await
        .expect("opencode task");
}

#[cfg(unix)]
fn exported() -> Option<Tokens> {
    Some(Tokens {
        input: 2500,
        output: 24,
        cache_read: 500,
        reported_cost_nano_usd: Some(8_010_000),
        cache_write: 0,
    })
}

#[cfg(unix)]
#[tokio::test]
async fn opencode_usage_exports_once_per_session_and_finished_turn() {
    let f = Fixture::new().await;
    fake_opencode(&f);
    let home = f.root.path();
    let calls = || fs::read_to_string(home.join("calls")).unwrap_or_default();
    let session = |id: &'static str| opencode_session(&f, id);
    session("ses_taskroot").await;
    let summed = exported();
    for _ in 0..3 {
        let usage = f.svc.usage("a").await.expect("usage");
        assert_eq!(
            (usage.tokens.clone(), usage.truncated),
            (summed.clone(), false)
        );
    }
    assert_eq!(calls(), "ses_taskroot\n");
    // A finished turn may have added tokens: the next read exports again, once.
    report(&f, r#"{"v":1,"event":"idle"}"#).await;
    for _ in 0..2 {
        f.svc.usage("a").await.expect("usage");
    }
    assert_eq!(calls(), "ses_taskroot\nses_taskroot\n");
    // Another session is another export; it is not this fixture's, so it is reported.
    session("ses_taskchild").await;
    let other = f.svc.usage("a").await.expect("usage");
    assert_eq!((other.tokens, other.truncated), (None, true));
    // A session id that could be read as an option never reaches the CLI.
    session("-h").await;
    let odd = f.svc.usage("a").await.expect("usage");
    assert_eq!((odd.tokens, odd.truncated), (None, false));
    assert_eq!(calls(), "ses_taskroot\nses_taskroot\nses_taskchild\n");
}

#[cfg(unix)]
#[tokio::test]
async fn a_failed_opencode_export_is_read_again_after_30_seconds() {
    let f = Fixture::new().await;
    fake_opencode(&f);
    let home = f.root.path();
    let calls = || {
        fs::read_to_string(home.join("calls"))
            .unwrap_or_default()
            .lines()
            .count()
    };
    opencode_session(&f, "ses_taskroot").await;
    fs::write(home.join("fail"), "").expect("owned failure switch");
    let read = || async {
        let usage = f.svc.usage("a").await.expect("usage");
        (usage.tokens, usage.truncated)
    };
    assert_eq!(read().await, (None, true));
    assert_eq!(read().await, (None, true));
    assert_eq!(calls(), 1, "a failure is kept for a while");
    fs::remove_file(home.join("fail")).expect("owned failure switch");
    f.svc.exports.expire_failures("a");
    assert_eq!(read().await, (exported(), false));
    assert_eq!(calls(), 2, "and read again once it is 30 seconds old");
    // A usage that was read stays until the next finished turn, however old it gets.
    f.svc.exports.expire_failures("a");
    assert_eq!(read().await, (exported(), false));
    assert_eq!(calls(), 2);
}

#[cfg(unix)]
#[tokio::test]
async fn closing_retries_a_failed_opencode_export_once() {
    let f = Fixture::new().await;
    fake_opencode(&f);
    let home = f.root.path();
    let calls = || {
        fs::read_to_string(home.join("calls"))
            .unwrap_or_default()
            .lines()
            .count()
    };
    opencode_session(&f, "ses_taskroot").await;
    fs::write(home.join("fail"), "").expect("owned failure switch");
    let usage = f.svc.usage("a").await.expect("usage");
    assert_eq!((usage.tokens, usage.truncated), (None, true));
    // The failure is still fresh, but a closed task keeps the usage read at closure.
    fs::remove_file(home.join("fail")).expect("owned failure switch");
    let closing = f.svc.closure_usage("a").await;
    assert_eq!((closing.tokens, closing.truncated), (exported(), false));
    assert_eq!(calls(), 2);
    // A retry that fails again is reported as unread, after exactly one more export.
    fs::write(home.join("fail"), "").expect("owned failure switch");
    report(&f, r#"{"v":1,"event":"idle"}"#).await;
    let failed = f.svc.usage("a").await.expect("usage");
    assert_eq!((failed.tokens, failed.truncated), (None, true));
    let closing = f.svc.closure_usage("a").await;
    assert_eq!((closing.tokens, closing.truncated), (None, true));
    assert_eq!(calls(), 4);
}

/// opencode 2 has no `export`: its launch leaves a mark, and its tokens stay unknown.
#[tokio::test]
async fn opencode_2_is_never_asked_to_export_its_session() {
    let f = Fixture::new().await;
    fake_opencode(&f);
    opencode_session(&f, "ses_taskroot").await;
    let data = f.svc.paths.data_dir.join("agents/a");
    fs::create_dir_all(&data).expect("owned task folder");
    fs::write(data.join(crate::start::STANDALONE_MARK), "").expect("owned mark");
    for _ in 0..2 {
        let usage = f.svc.usage("a").await.expect("usage");
        assert_eq!((usage.tokens, usage.truncated), (None, false));
    }
    let closing = f.svc.closure_usage("a").await;
    assert_eq!((closing.tokens, closing.truncated), (None, false));
    assert!(!f.root.path().join("calls").exists(), "nothing was run");
}

#[tokio::test]
async fn an_opencode_question_waits_with_the_question_copy() {
    let f = Fixture::new().await;
    report(&f, r#"{"v":1,"event":"working","sessionId":"ses_root"}"#).await;
    report(
        &f,
        r#"{"v":1,"event":"needsInput","kind":"question","message":"Which option?"}"#,
    )
    .await;
    let waiting = f.svc.get("a").await.expect("waiting task");
    assert_eq!(waiting.state, AgentState::Waiting);
    assert_eq!(
        waiting.attention.expect("attention").message,
        "opencode 질문: Which option?"
    );
    report(&f, RESOLVED).await;
    assert_eq!(f.state().await, AgentState::Running);
}
