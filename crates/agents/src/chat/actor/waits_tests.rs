//! A tool that waits until another program lets go of the conversation it is to open.

use super::{
    super::{
        launch::open_of,
        model::{ChatProcess, ChatRecord},
        reopen::ReopenFor,
        test_fixture::Fixture,
    },
    Actor, OPEN,
    idle_tests::{Host, conversation, hosted},
};
use crate::{
    model::{GetAgent, TaskLocation},
    store,
};
use serde_json::Value;
use tokio::time::{Duration, Instant, timeout};

/// As the window gets it.
async fn waits(f: &Fixture) -> Option<Value> {
    let shown = f.svc.conversation(GetAgent { id: "a".into() }).await;
    let shown = serde_json::to_value(shown.expect("conversation")).expect("JSON");
    shown.get("waitsTool").cloned()
}

fn limit(actor: &Actor) -> Option<Instant> {
    actor.link.as_ref().expect("connected").open_until
}

/// The tool says one thing, and that is stored.
pub(super) async fn says(host: &Host, actor: &mut Actor, seq: u64, kind: &str, value: &str) {
    host.say(seq, kind, value);
    let link = actor.link.as_mut().expect("connected");
    let entry = timeout(Duration::from_secs(20), link.client.next()).await;
    actor.records(entry.expect("in time")).await;
}

/// The tool is about to open a conversation that a terminal had.
fn opening(record: &mut ChatRecord) {
    record.process = ChatProcess::Starting;
    record.from_terminal = true;
}

#[tokio::test]
async fn waiting_for_the_tool_is_seen_and_ends() {
    let opened = r#"{"conversation":"c","replaced":false}"#;
    let ends = [
        ("opened", opened, false),
        ("openFailed", r#"{"type":"inUse"}"#, true),
    ];
    for (kind, value, asks_again) in ends {
        let f = Fixture::new();
        let (mut actor, _sender, mut task) = conversation(&f, opening).await;
        let folder = tempfile::tempdir().expect("work folder");
        task.workdir = folder.path().display().to_string();
        task.location = TaskLocation::Directory;
        let written = f.svc.db.write(move |tx| store::put(tx, &task)).await;
        written.expect("owned write");
        let host = hosted(&f, &mut actor, false, true).await;
        let first = limit(&actor).expect("a limit");
        assert_eq!(waits(&f).await, None);

        says(&host, &mut actor, 1, "openWaits", "null").await;
        assert_eq!(waits(&f).await, Some(Value::Bool(true)));
        let later = limit(&actor).expect("a limit") - first;
        assert!(later >= OPEN, "{later:?}");
        tokio::time::pause();
        let past = first - Instant::now() + Duration::from_secs(1);
        tokio::time::advance(past).await;
        actor.due().await;
        tokio::time::resume();
        assert_eq!(f.row("a").await.record.failure, None, "not given up");

        says(&host, &mut actor, 2, kind, value).await;
        assert_eq!(waits(&f).await, None, "{kind}");
        assert_eq!(limit(&actor), None);
        // Until it has opened once the terminal's program may still have it.
        actor.end_tool().await.expect("ended");
        let reopened = actor.reopen_as(ReopenFor::User, false).await;
        let (chat, _) = reopened.expect("a new generation");
        let open = open_of(&chat, Vec::new(), Vec::new());
        assert_eq!(open.from_terminal, asks_again, "{kind}");
    }
}

#[tokio::test]
async fn a_restarted_daemon_goes_on_waiting() {
    for waits in [false, true] {
        let f = Fixture::new();
        let (mut actor, _sender, _) = conversation(&f, opening).await;
        f.write("a", move |tx, chat, _| {
            chat.record.waits_tool = waits;
            super::super::store::update(tx, chat)
        })
        .await;
        let before = Instant::now();
        let _host = hosted(&f, &mut actor, false, true).await;
        let given = limit(&actor).expect("a limit") - before;
        // One that does not wait has the time that every tool has.
        assert_eq!(given > OPEN + Duration::from_secs(60), waits, "{given:?}");
    }
}

#[tokio::test]
async fn the_end_of_the_tool_ends_the_wait() {
    let f = Fixture::new();
    let (mut actor, _sender, _) = conversation(&f, opening).await;
    let host = hosted(&f, &mut actor, false, true).await;
    says(&host, &mut actor, 1, "openWaits", "null").await;
    assert_eq!(waits(&f).await, Some(Value::Bool(true)));
    actor.end_tool().await.expect("ended");
    let record = f.row("a").await.record;
    assert_eq!(
        (record.process, record.waits_tool),
        (ChatProcess::Off, false)
    );
    assert!(record.from_terminal);
}
