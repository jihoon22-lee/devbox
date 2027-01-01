//! Rules that hold however the records come: batches, late words and one alert.

use super::apply::Change;
use super::apply_fixture::*;
use super::model::*;
use super::test_fixture::Fixture;
use crate::{model::Attention, state::AgentState};
use devbox_core::HubMessage;
use devbox_harness::{
    adapter::{Event, FailReason, TurnBy, TurnEnd},
    model::{ChatItemBody, NoticeCode, RequestState},
    wire::Entry,
};

fn opened(version: Option<&str>, replaced: bool) -> Change {
    event(Event::Opened {
        conversation: "c".into(),
        version: version.map(Into::into),
        replaced,
    })
}

fn notices(items: &[TimelineItem]) -> Vec<NoticeCode> {
    items
        .iter()
        .filter_map(|item| match item.body {
            ChatItemBody::Notice { code, .. } => Some(code),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn an_opening_is_stored_also_from_an_unknown_process() {
    let f = Fixture::new();
    f.chat("a", AgentState::Idle).await;
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Unknown;
        chat.record.version = Some("0.9.0".into());
        Ok(())
    })
    .await;
    f.apply("a", vec![opened(None, false)]).await;
    let record = f.row("a").await.record;
    assert_eq!(record.conversation.map(|c| c.id).as_deref(), Some("c"));
    assert_eq!(record.process, ChatProcess::On);
    // Only what this opening said.
    assert_eq!(record.version, None);
}

fn tool_turn(turn: &str, quiet: bool) -> Change {
    event(Event::TurnStarted {
        turn: turn.into(),
        by: TurnBy::Tool,
        quiet,
    })
}

/// The state, the number of alerts, the alert and the notices of the timeline.
async fn outcome(
    f: &Fixture,
    id: &str,
    before: AgentState,
    changes: Vec<Change>,
    together: bool,
) -> (AgentState, u64, Option<Attention>, Vec<NoticeCode>) {
    f.chat(id, before).await;
    if together {
        f.apply(id, changes).await;
    } else {
        for change in changes {
            f.apply(id, vec![change]).await;
        }
    }
    let task = f.task(id).await;
    let items = f.items(id).await;
    (
        task.state,
        task.activity_seq,
        task.attention,
        notices(&items),
    )
}

#[tokio::test]
async fn batching_changes_neither_the_state_nor_the_alerts() {
    let f = Fixture::new();
    let review = || {
        vec![
            tool_turn("t", false),
            said("k", "t", false, "done"),
            completed("t"),
        ]
    };
    let quiet = || {
        vec![
            started("t"),
            said("k", "t", false, "done"),
            completed("t"),
            tool_turn("q", true),
            completed("q"),
        ]
    };
    // The last change of this one is missing: the quiet turn still runs.
    let compacting = || {
        let mut changes = quiet();
        changes.pop();
        changes
    };
    for (name, before, state, script) in [
        (
            "review",
            AgentState::Review,
            AgentState::Idle,
            &review as &dyn Fn() -> Vec<Change>,
        ),
        ("quiet", AgentState::Idle, AgentState::Idle, &quiet),
        (
            "compacting",
            AgentState::Idle,
            AgentState::Running,
            &compacting,
        ),
    ] {
        let one = outcome(&f, &format!("{name}-one"), before, script(), true).await;
        let many = outcome(&f, &format!("{name}-many"), before, script(), false).await;
        assert_eq!(one, many, "{name}");
        assert_eq!((one.0, one.1), (state, 1), "{name}");
        let kind = one.2.as_ref().map(|alert| alert.kind.as_str());
        assert_eq!(kind, Some("idle"), "{name}");
    }
}

#[tokio::test]
async fn a_late_word_moves_only_an_instruction_on_its_way() {
    let f = Fixture::new();
    f.running("a").await;
    for (id, state) in [
        ("withdrawn", InstructionState::Withdrawn),
        ("accepted", InstructionState::Accepted),
        ("unknown", InstructionState::Unknown),
    ] {
        f.instruct("a", id, state).await;
        let returned = event(Event::Returned {
            instruction: id.into(),
        });
        let refused = event(Event::Refused {
            instruction: id.into(),
            message: "no".into(),
        });
        f.apply("a", vec![returned]).await;
        if state != InstructionState::Unknown {
            f.apply("a", vec![refused]).await;
            assert_eq!(f.instruction(id).await.state, state, "{id}");
        }
    }
    let unknown = f.instruction("unknown").await;
    assert_eq!(unknown.state, InstructionState::Queued);
}

#[tokio::test]
async fn an_alert_never_ends_in_a_colon() {
    let f = Fixture::new();
    f.running("a").await;
    f.apply("a", vec![approval("r", None, " \n")]).await;
    let note = f.task("a").await.attention.expect("note");
    assert_eq!(note.message, "명령 실행을 승인해 주세요");
    f.apply("a", vec![closed_request("r")]).await;
    let failed = TurnEnd::Failed {
        reason: FailReason::Other,
        message: String::new(),
    };
    f.apply("a", vec![started("t"), ended("t", failed)]).await;
    let note = f.task("a").await.attention.expect("note");
    assert_eq!(note.message, "답변을 끝내지 못했습니다");
}

#[tokio::test]
async fn the_end_of_a_turn_settles_its_send_and_only_its_requests() {
    let f = Fixture::new();
    f.running("a").await;
    f.instruct("a", "i", InstructionState::Sending).await;
    f.apply(
        "a",
        vec![
            started("t"),
            approval("mine", Some("t"), "ls"),
            approval("other", None, "ls"),
            completed("t"),
        ],
    )
    .await;
    assert_eq!(f.instruction("i").await.state, InstructionState::Unknown);
    let requests: Vec<_> = f
        .items("a")
        .await
        .into_iter()
        .filter_map(|item| match item.body {
            ChatItemBody::Request(request) => {
                let gone = request.state == RequestState::Gone;
                Some((request.id, item.open, gone))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        requests,
        [("mine".into(), false, true), ("other".into(), true, false)]
    );
}

#[tokio::test]
async fn the_actors_notices_say_what_happened() {
    let f = Fixture::new();
    f.starting("a").await;
    f.apply("a", vec![opened(None, true)]).await;
    let lost = Entry::Lost { from: 1, to: 1 };
    let long = Entry::TooLong {
        stream: devbox_harness::adapter::Stream::Out,
        bytes: 9,
    };
    f.apply(
        "a",
        vec![
            Change::Entry(record(1, lost, "")),
            Change::Entry(record(2, long, "")),
            started("t"),
            ended("t", TurnEnd::Quiet),
        ],
    )
    .await;
    use NoticeCode as N;
    assert_eq!(
        notices(&f.items("a").await),
        [
            N::NewConversation,
            N::OutputLost,
            N::LineTooLong,
            N::EndedQuietly
        ]
    );
    assert!(f.task("a").await.attention.is_none());
}

#[tokio::test]
async fn the_alert_moves_to_the_request_still_open_without_telling_again() {
    let f = Fixture::new();
    f.running("a").await;
    f.apply("a", vec![approval("r1", None, "one")]).await;
    f.apply("a", vec![approval("r2", None, "two")]).await;
    let before = f.task("a").await.attention.expect("note");
    let mut told = f.svc.hub.subscribe("agents.attention");
    f.apply("a", vec![closed_request("r2")]).await;
    let after = f.task("a").await.attention.expect("note");
    assert_eq!(after.message, "명령 실행을 승인해 주세요: one");
    assert_eq!(after.request, Some(1));
    assert_eq!((after.seq, after.at_ms), (before.seq, before.at_ms));
    let quiet = std::time::Duration::from_millis(50);
    let again: Result<Option<HubMessage>, _> = tokio::time::timeout(quiet, told.recv()).await;
    assert!(again.is_err());
}
