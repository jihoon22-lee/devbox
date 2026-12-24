//! When a compaction may be asked for, and what ends it.

use super::apply::Change;
use super::apply_fixture::*;
use super::compact::compact;
use super::model::*;
use super::next::PendingSetting;
use super::queue::{Decided, decide};
use super::settings;
use super::submit::Refusal;
use super::test_fixture::Fixture;
use super::wire::CompactChat;
use crate::{model::AgentsError, state::AgentState};
use devbox_harness::{
    adapter::{ChatFeatures, Command, Event, TurnBy, TurnEnd},
    model::{ChatItemBody, ChosenSettings, NoticeCode, NoticeLevel, SettingKey},
};

type Asked = Result<Option<Command>, AgentsError>;

async fn ask(f: &Fixture, id: &str, generation: u32, linked: bool) -> Asked {
    let p = CompactChat {
        id: id.into(),
        generation,
    };
    f.write(id, move |tx, chat, _| {
        Ok(match compact(tx, chat, &p, linked) {
            Ok(command) => Ok(command),
            Err(Refusal::Domain(error)) => Err(error),
            Err(Refusal::Sql(error)) => return Err(error),
        })
    })
    .await
}

/// A conversation whose idle tool was asked to compact.
async fn compacting(f: &Fixture, id: &str) {
    f.running(id).await;
    let command = ask(f, id, 1, true).await.expect("asked");
    assert_eq!(command, Some(Command::Compact));
}

fn turn(turn: &str, by: TurnBy, quiet: bool) -> Change {
    let turn = turn.into();
    event(Event::TurnStarted { turn, by, quiet })
}

fn failed(message: &str) -> Change {
    let message = message.into();
    event(Event::CompactFailed { message })
}

/// Turn, level and text of each notice that a compaction failed.
async fn told(f: &Fixture, id: &str) -> Vec<(Option<String>, NoticeLevel, String)> {
    let items = f.items(id).await.into_iter();
    items
        .filter_map(|item| match item.body {
            ChatItemBody::Notice {
                level,
                code: NoticeCode::CompactFailed,
                text,
            } => Some((item.turn, level, text)),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn only_an_idle_tool_that_can_is_asked() {
    let f = Fixture::new();
    f.running("a").await;
    let changed = ask(&f, "a", 9, true).await.expect_err("another generation");
    assert!(matches!(
        changed,
        AgentsError::ChatChanged { generation: 1 }
    ));
    type Hinders = fn(&mut ChatRecord);
    let cases: [(&str, Hinders); 5] = [
        ("off", |record| record.process = ChatProcess::Off),
        ("failed", |record| record.failure = Some(ChatFailure::Lost)),
        ("awaiting", |record| record.awaiting_turn = Some("i".into())),
        ("asked", |record| {
            record.tool = "synthetic".into();
            settings::change(record, SettingKey::Effort, Some("high".into()), 1);
            assert_eq!(settings::setting(record), Some(PendingSetting::ByItself));
            assert!(settings::ask(record, 1).is_some());
        }),
        ("cannot", |record| {
            record.features = Some(ChatFeatures::default())
        }),
    ];
    for (id, hinder) in cases {
        f.running(id).await;
        f.write(id, move |_, chat, _| {
            hinder(&mut chat.record);
            Ok(())
        })
        .await;
    }
    f.running("turn").await;
    f.apply("turn", vec![started("t")]).await;
    f.running("request").await;
    f.apply("request", vec![approval("r", None, "ls")]).await;
    f.running("sending").await;
    f.instruct("sending", "i", InstructionState::Sending).await;
    let ids = cases.map(|(id, _)| (id, true));
    let more = [
        ("turn", true),
        ("request", true),
        ("sending", true),
        ("a", false),
    ];
    for (id, linked) in ids.into_iter().chain(more) {
        let refused = ask(&f, id, 1, linked).await;
        let unavailable = matches!(refused, Err(AgentsError::CompactUnavailable {}));
        assert!(unavailable, "{id}: {refused:?}");
        assert_eq!(f.row(id).await.record.compacting, None, "{id}");
    }

    compacting(&f, "b").await;
    let since = f.row("b").await.record.compacting;
    assert!(since.is_some());
    assert_eq!(ask(&f, "b", 1, true).await.expect("again"), None);
    assert_eq!(f.row("b").await.record.compacting, since);
}

#[tokio::test]
async fn nothing_goes_out_while_the_tool_compacts() {
    let f = Fixture::new();
    compacting(&f, "a").await;
    f.instruct("a", "waits", InstructionState::Queued).await;
    let next = async || {
        f.write("a", |tx, chat, task| decide(tx, chat, task, false))
            .await
    };
    assert!(matches!(next().await, Decided::Nothing));
    f.write("a", |_, chat, _| {
        chat.record.tool = "synthetic".into();
        let wide = Some("wide".into());
        settings::change(&mut chat.record, SettingKey::Permission, wide, 1);
        Ok(())
    })
    .await;
    assert!(matches!(next().await, Decided::Nothing));
    f.apply("a", vec![failed("")]).await;
    assert!(matches!(next().await, Decided::Reopen));
}

#[tokio::test]
async fn a_compaction_is_over_with_its_turn() {
    let f = Fixture::new();
    let asked = || turn("c", TurnBy::User, true);
    // It is over in all of them after the last change.
    for (id, script, state) in [
        ("done", vec![asked(), completed("c")], AgentState::Idle),
        (
            "stopped",
            vec![asked(), ended("c", TurnEnd::Interrupted)],
            AgentState::Idle,
        ),
        // Its end was not seen.
        (
            "next",
            vec![asked(), turn("t", TurnBy::Tool, false)],
            AgentState::Running,
        ),
        // One that the tool started came first.
        (
            "own",
            vec![
                turn("t", TurnBy::Tool, false),
                completed("t"),
                turn("q", TurnBy::Tool, true),
                completed("q"),
                asked(),
                completed("c"),
            ],
            AgentState::Idle,
        ),
    ] {
        compacting(&f, id).await;
        f.write(id, |_, chat, _| {
            chat.record.carried = Some(ChosenSettings::default());
            Ok(())
        })
        .await;
        for change in script {
            assert!(f.row(id).await.record.compacting.is_some(), "{id}");
            f.apply(id, vec![change]).await;
        }
        let record = f.row(id).await.record;
        assert_eq!(record.compacting, None, "{id}");
        assert_eq!(record.carried, Some(ChosenSettings::default()), "{id}");
        assert_eq!(f.task(id).await.state, state, "{id}");
        assert_eq!(told(&f, id).await, [], "{id}");
    }
}

#[tokio::test]
async fn a_compaction_that_fails_says_so_once() {
    let f = Fixture::new();
    compacting(&f, "a").await;
    f.apply("a", vec![failed("not now"), failed("late")]).await;
    let expected = (None, NoticeLevel::Error, "not now".to_owned());
    assert_eq!(told(&f, "a").await, [expected]);
    assert_eq!(f.row("a").await.record.compacting, None);
    assert_eq!(f.task("a").await.state, AgentState::Idle);
}

#[tokio::test]
async fn the_end_of_the_process_ends_a_compaction() {
    let f = Fixture::new();
    // No turn was open, so nothing of the user is lost and the conversation can go on.
    for asked in [false, true] {
        let id = if asked { "told" } else { "alone" };
        compacting(&f, id).await;
        f.instruct(id, "waits", InstructionState::Queued).await;
        f.apply(id, vec![over(asked)]).await;
        let record = f.row(id).await.record;
        assert_eq!((record.compacting, record.failure), (None, None));
        assert_eq!(record.process, ChatProcess::Off);
        assert_eq!(record.paused, (!asked).then_some(PauseReason::Ended));
        let task = f.task(id).await;
        assert_eq!((task.state, task.attention), (AgentState::Idle, None));
        let told = told(&f, id).await;
        assert_eq!(told, [(None, NoticeLevel::Error, String::new())]);
        f.write(id, |tx, _, _| {
            tx.execute("DELETE FROM agents_instructions", [])
        })
        .await;
    }
    // In its turn the tool broke off its work, as in every other one.
    compacting(&f, "turn").await;
    f.apply("turn", vec![turn("c", TurnBy::User, true), over(false)])
        .await;
    let record = f.row("turn").await.record;
    assert_eq!(
        (record.compacting, record.failure),
        (None, Some(ChatFailure::Lost))
    );
    let told = told(&f, "turn").await;
    assert_eq!(
        told,
        [(Some("c".into()), NoticeLevel::Error, String::new())]
    );
}
