//! When the reservations stop, in which order they stand and what a change may touch.

mod rpc;

use super::apply_fixture::*;
use super::model::*;
use super::queue::{Decided, change, chat_queue, decide, mark_sending, pause};
use super::store::{self as chats, InstructionRow};
use super::submit::{Refusal, submit};
use super::test_fixture::Fixture;
use crate::{model::AgentsError, state::AgentState};
use devbox_harness::adapter::{
    ChatContent, ChatFeatures, Conversation, Event, FailReason, Open, TurnBy, TurnEnd,
};

const FEATURES: ChatFeatures = ChatFeatures {
    stops_subagents: false,
    steer: true,
    compact: true,
    slash_text: true,
    work: true,
    images: false,
};

fn said_text(text: &str) -> ChatContent {
    ChatContent::Text {
        text: text.into(),
        images: vec![],
    }
}

pub(super) async fn asked(f: &Fixture, id: &str, request: &str, how: SubmitHow) {
    let p = SubmitInstruction {
        id: id.into(),
        request_id: request.into(),
        generation: 1,
        content: said_text(request),
        how,
        trust: None,
        stop_running: false,
        confirmed: None,
    };
    let paths = f.svc.paths.clone();
    f.write(id, move |tx, chat, task| {
        submit(tx, chat, task, &p, FEATURES, &paths, true).expect("submit");
        Ok(())
    })
    .await;
}

/// What the actor does after a write: `next_step`, and the instruction it names is marked.
pub(super) async fn send_next(f: &Fixture, id: &str) -> Option<String> {
    f.write(id, |tx, chat, task| {
        let Decided::Send(mut row) = decide(tx, chat, task, false)? else {
            return Ok(None);
        };
        mark_sending(tx, chat, &mut row)?;
        Ok(Some(row.id))
    })
    .await
}

pub(super) async fn queue(f: &Fixture, id: &str) -> ChatQueue {
    f.write(id, |tx, chat, _| chat_queue(tx, chat)).await
}

pub(super) async fn changed(f: &Fixture, id: &str, to: QueueChange) -> Result<(), AgentsError> {
    let p = ChangeQueue {
        id: id.into(),
        generation: 1,
        change: to,
        trust: None,
        stop_running: false,
        confirmed: None,
    };
    let paths = f.svc.paths.clone();
    f.write(id, move |tx, chat, task| {
        Ok(match change(tx, chat, task, &p, FEATURES, &paths) {
            Ok(()) => Ok(()),
            Err(Refusal::Domain(error)) => Err(error),
            Err(Refusal::Sql(error)) => return Err(error),
        })
    })
    .await
}

fn order(queue: &ChatQueue) -> Vec<&str> {
    queue.items.iter().map(|row| row.id.as_str()).collect()
}

/// An open turn, with a reservation `a` when asked.
pub(super) async fn answering(f: &Fixture, id: &str, reserved: bool) {
    f.running(id).await;
    f.apply(id, vec![started("t1")]).await;
    if reserved {
        asked(f, id, &format!("{id}-a"), SubmitHow::Queue).await;
    }
}

#[tokio::test]
async fn a_stop_needs_something_that_waits() {
    let f = Fixture::new();
    let failed = TurnEnd::Failed {
        reason: FailReason::Other,
        message: "x".into(),
    };
    let replaced = event(Event::Opened {
        conversation: "c2".into(),
        version: None,
        replaced: true,
    });
    let cases = [
        (
            PauseReason::Interrupted,
            vec![ended("t1", TurnEnd::Interrupted)],
        ),
        (PauseReason::Failed, vec![ended("t1", failed)]),
        (PauseReason::Ended, vec![over(false)]),
        (PauseReason::Replaced, vec![replaced]),
    ];
    for (number, (reason, changes)) in cases.into_iter().enumerate() {
        for reserved in [false, true] {
            let id = format!("c{number}{reserved}");
            answering(&f, &id, reserved).await;
            f.apply(&id, changes.clone()).await;
            let expected = reserved.then_some(reason);
            assert_eq!(queue(&f, &id).await.paused, expected, "{id}");
        }
    }
    for reserved in [false, true] {
        let id = format!("restart{reserved}");
        answering(&f, &id, reserved).await;
        f.write(&id, |tx, chat, _| pause(tx, chat, PauseReason::Restarted))
            .await;
        let expected = reserved.then_some(PauseReason::Restarted);
        assert_eq!(queue(&f, &id).await.paused, expected, "{id}");
    }
}

#[tokio::test]
async fn a_completed_turn_and_an_asked_end_do_not_stop() {
    let f = Fixture::new();
    for (id, changes) in [("done", completed("t1")), ("asked", over(true))] {
        answering(&f, id, true).await;
        f.apply(id, vec![changes]).await;
        assert_eq!(queue(&f, id).await.paused, None, "{id}");
    }
}

#[tokio::test]
async fn a_failure_turns_what_is_not_out_into_the_first_reservation() {
    let f = Fixture::new();
    f.starting("a").await;
    asked(&f, "a", "later", SubmitHow::Queue).await;
    asked(&f, "a", "typed", SubmitHow::Send).await;
    let failure = ChatFailure::Start {
        text: String::new(),
    };
    f.apply(
        "a",
        vec![super::apply::Change::Failed { at_ms: 1, failure }],
    )
    .await;
    let now = queue(&f, "a").await;
    assert_eq!(now.paused, Some(PauseReason::Ended));
    assert_eq!(now.direct, None);
    assert_eq!(order(&now), ["typed", "later"]);
    assert_eq!(send_next(&f, "a").await, None);
}

/// Two instructions steered into the open turn, with a reservation `a` made before them.
async fn steered(f: &Fixture, id: &str) {
    answering(f, id, false).await;
    asked(f, id, &format!("{id}-a"), SubmitHow::Queue).await;
    for steer in ["s1", "s2"] {
        let how = SubmitHow::Steer { turn: "t1".into() };
        asked(f, id, &format!("{id}-{steer}"), how).await;
    }
}

pub(super) fn returned(instruction: &str) -> super::apply::Change {
    event(Event::Returned {
        instruction: instruction.into(),
    })
}

#[tokio::test]
async fn what_comes_back_stands_in_the_order_it_was_sent() {
    let f = Fixture::new();
    steered(&f, "once").await;
    f.apply("once", vec![returned("once-s2"), returned("once-s1")])
        .await;
    steered(&f, "apart").await;
    f.apply("apart", vec![returned("apart-s2")]).await;
    f.apply("apart", vec![returned("apart-s1")]).await;
    for id in ["once", "apart"] {
        let now = queue(&f, id).await;
        let expected = [format!("{id}-s1"), format!("{id}-s2"), format!("{id}-a")];
        assert_eq!(order(&now), expected, "{id}");
        assert_eq!(now.paused, Some(PauseReason::Returned), "{id}");
    }
}

#[tokio::test]
async fn a_return_keeps_the_reason_of_a_stop_and_gives_way_to_a_later_one() {
    let f = Fixture::new();
    steered(&f, "stopped").await;
    f.apply("stopped", vec![ended("t1", TurnEnd::Interrupted)])
        .await;
    // Both went unconfirmed with the turn; the word comes late.
    f.apply("stopped", vec![returned("stopped-s1")]).await;
    let now = queue(&f, "stopped").await;
    assert_eq!(now.paused, Some(PauseReason::Unknown));
    f.apply("stopped", vec![returned("stopped-s2")]).await;
    let now = queue(&f, "stopped").await;
    assert_eq!(now.paused, Some(PauseReason::Interrupted));

    steered(&f, "later").await;
    f.apply(
        "later",
        vec![
            returned("later-s1"),
            returned("later-s2"),
            ended("t1", TurnEnd::Interrupted),
        ],
    )
    .await;
    let now = queue(&f, "later").await;
    assert_eq!(now.paused, Some(PauseReason::Interrupted));
}

#[tokio::test]
async fn a_refused_steer_stops_an_empty_queue() {
    let f = Fixture::new();
    for (id, earlier, reason) in [
        ("empty", None, PauseReason::Returned),
        ("held", Some(PauseReason::User), PauseReason::User),
    ] {
        answering(&f, id, false).await;
        let how = SubmitHow::Steer { turn: "t1".into() };
        asked(&f, id, &format!("{id}-s"), how).await;
        if earlier.is_some() {
            changed(&f, id, QueueChange::Pause).await.expect("pause");
        }
        let refused = event(Event::Refused {
            instruction: format!("{id}-s"),
            message: "no".into(),
        });
        f.apply(id, vec![refused]).await;
        let now = queue(&f, id).await;
        assert_eq!(now.paused, Some(reason), "{id}");
        assert_eq!(now.items[0].state, InstructionState::Refused, "{id}");
        assert_eq!(now.items[0].reason.as_deref(), Some("no"), "{id}");
    }
}

#[tokio::test]
async fn a_typed_instruction_is_named_until_it_goes_out() {
    let f = Fixture::new();
    f.starting("a").await;
    asked(&f, "a", "typed", SubmitHow::Send).await;
    assert_eq!(queue(&f, "a").await.direct.as_deref(), Some("typed"));
    assert_eq!(send_next(&f, "a").await, None);
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::On;
        Ok(())
    })
    .await;
    assert_eq!(send_next(&f, "a").await.as_deref(), Some("typed"));
    assert_eq!(queue(&f, "a").await.direct, None);
}

#[tokio::test]
async fn a_removed_direct_instruction_never_goes_out() {
    let f = Fixture::new();
    f.starting("a").await;
    asked(&f, "a", "typed", SubmitHow::Send).await;
    let remove = QueueChange::Remove {
        instruction: "typed".into(),
        version: 1,
    };
    changed(&f, "a", remove).await.expect("remove");
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::On;
        Ok(())
    })
    .await;
    assert_eq!(queue(&f, "a").await.direct, None);
    assert_eq!(send_next(&f, "a").await, None);
}

#[tokio::test]
async fn a_change_needs_the_version_that_was_seen() {
    let f = Fixture::new();
    answering(&f, "a", true).await;
    let edit = |version, text: &str| QueueChange::Edit {
        instruction: "a-a".into(),
        version,
        content: said_text(text),
    };
    changed(&f, "a", edit(1, "new")).await.expect("edit");
    for stale in [
        edit(1, "lost"),
        QueueChange::Remove {
            instruction: "a-a".into(),
            version: 1,
        },
    ] {
        let refused = changed(&f, "a", stale).await.expect_err("stale");
        assert!(matches!(refused, AgentsError::InstructionChanged {}));
    }
    let now = queue(&f, "a").await;
    assert_eq!(now.items[0].version, 2);
    assert_eq!(now.items[0].content, said_text("new"));
    let other = QueueChange::Settle {
        instruction: "a-a".into(),
        delivered: true,
    };
    let refused = changed(&f, "a", other).await.expect_err("not unconfirmed");
    assert!(matches!(refused, AgentsError::InstructionChanged {}));
}

#[tokio::test]
async fn a_word_that_the_tool_holds_it_outlives_the_turn() {
    let f = Fixture::new();
    answering(&f, "a", false).await;
    asked(&f, "a", "s", SubmitHow::Steer { turn: "t1".into() }).await;
    let waiting = event(Event::Waiting {
        instruction: "s".into(),
    });
    f.apply("a", vec![waiting, completed("t1")]).await;
    assert_eq!(f.instruction("s").await.state, InstructionState::Sending);
    let task = f.task("a").await;
    assert_eq!(task.state, AgentState::Running);
    assert_eq!(task.attention, None);
    f.apply("a", vec![over(false)]).await;
    assert_eq!(f.instruction("s").await.state, InstructionState::Unknown);
}

#[tokio::test]
async fn the_command_list_is_bounded() {
    let f = Fixture::new();
    f.running("a").await;
    let commands = (0..501)
        .map(|number| devbox_harness::adapter::ChatCommand {
            name: format!("c{number}"),
            description: "글".repeat(201),
        })
        .collect();
    f.apply("a", vec![event(Event::Commands(commands))]).await;
    let kept = f.row("a").await.record.commands.expect("commands");
    assert_eq!(kept.len(), 500);
    assert!(
        kept.iter()
            .all(|command| command.description.chars().count() == 200)
    );
}

#[tokio::test]
async fn a_delivery_the_user_confirms_becomes_an_item() {
    let f = Fixture::new();
    answering(&f, "a", false).await;
    let row = InstructionRow {
        id: "lost".into(),
        place: 1,
        state: InstructionState::Unknown,
        version: 1,
        hash: "h".into(),
        stored: Some(StoredInstruction {
            content: said_text("go on"),
            reason: None,
            at_ms: 1,
            in_tool: false,
            sent_with: None,
            sent_ms: None,
        }),
    };
    f.write("a", move |tx, chat, _| {
        chats::put_instruction(tx, chat, &row)
    })
    .await;
    let settle = QueueChange::Settle {
        instruction: "lost".into(),
        delivered: true,
    };
    changed(&f, "a", settle).await.expect("settle");
    let items = f.items("a").await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].turn, None);
    assert!(items[0].at_ms > 1);
    assert!(queue(&f, "a").await.items.is_empty());
    // A late word changes nothing now.
    f.apply("a", vec![returned("lost")]).await;
    assert_eq!(
        f.instruction("lost").await.state,
        InstructionState::Accepted
    );
}

/// What `submit` answers, with the write it was asked in.
async fn answered(f: &Fixture, id: &str, request: &str, text: &str, how: SubmitHow) -> String {
    let p = SubmitInstruction {
        id: id.into(),
        request_id: request.into(),
        generation: 1,
        content: said_text(text),
        how,
        trust: None,
        stop_running: false,
        confirmed: None,
    };
    let paths = f.svc.paths.clone();
    f.write(id, move |tx, chat, task| {
        Ok(match submit(tx, chat, task, &p, FEATURES, &paths, true) {
            Ok(_) => "stored".to_owned(),
            Err(Refusal::Domain(error)) => format!("{error:?}"),
            Err(Refusal::Sql(error)) => return Err(error),
        })
    })
    .await
}

#[tokio::test]
async fn a_quiet_turn_cannot_be_steered() {
    let f = Fixture::new();
    f.running("a").await;
    let quiet = event(Event::TurnStarted {
        turn: "t1".into(),
        by: TurnBy::User,
        quiet: true,
    });
    f.apply("a", vec![quiet]).await;
    let steer = SubmitHow::Steer { turn: "t1".into() };
    let answer = answered(&f, "a", "s", "go", steer).await;
    assert!(answer.starts_with("SteerUnavailable"), "{answer}");
    assert!(queue(&f, "a").await.items.is_empty());
}

#[tokio::test]
async fn the_reservations_hold_one_mebibyte_together() {
    let f = Fixture::new();
    answering(&f, "a", false).await;
    let most = "x".repeat(64 * 1024);
    for number in 0..16 {
        let request = format!("r{number}");
        let answer = answered(&f, "a", &request, &most, SubmitHow::Queue).await;
        assert_eq!(answer, "stored", "{number}");
    }
    let answer = answered(&f, "a", "over", "x", SubmitHow::Queue).await;
    assert!(answer.starts_with("InputTooLarge"), "{answer}");
    assert_eq!(queue(&f, "a").await.items.len(), 16);
}

#[tokio::test]
async fn a_row_that_cannot_be_read_holds_nothing_up() {
    let f = Fixture::new();
    f.starting("a").await;
    asked(&f, "a", "broken", SubmitHow::Send).await;
    asked(&f, "a", "behind", SubmitHow::Queue).await;
    f.write("a", |tx, chat, _| {
        tx.execute(
            "UPDATE agents_instructions SET body='{' WHERE id='broken'",
            [],
        )?;
        chat.record.process = ChatProcess::On;
        Ok(())
    })
    .await;
    assert_eq!(send_next(&f, "a").await.as_deref(), Some("behind"));
    f.write("a", |tx, _, _| {
        tx.execute(
            "UPDATE agents_instructions SET state='accepted' WHERE id='behind'",
            [],
        )?;
        Ok(())
    })
    .await;
    let answer = answered(&f, "a", "typed", "go", SubmitHow::Send).await;
    assert_eq!(answer, "stored");
    assert_eq!(send_next(&f, "a").await.as_deref(), Some("typed"));
    let shown = queue(&f, "a").await;
    assert!(shown.items.iter().any(|row| row.id == "broken"));
}

#[tokio::test]
async fn what_recall_found_used_stays_used() {
    let f = Fixture::new();
    f.starting("a").await;
    f.write("a", |_, chat, _| {
        chat.record.open = Some(Open {
            conversation: Some(Conversation {
                id: "c1".into(),
                used: true,
            }),
            ..Default::default()
        });
        Ok(())
    })
    .await;
    let opened = event(Event::Opened {
        conversation: "c1".into(),
        version: None,
        replaced: false,
    });
    f.apply("a", vec![opened]).await;
    let conversation = f.row("a").await.record.conversation.expect("conversation");
    assert!(conversation.used);
}

#[tokio::test]
async fn what_was_found_in_the_history_waits_for_no_turn() {
    let f = Fixture::new();
    f.running("a").await;
    f.instruct("a", "old", InstructionState::Unknown).await;
    f.write("a", |_, chat, _| {
        chat.record.open = Some(Open {
            unsettled: vec!["old".into()],
            ..Default::default()
        });
        Ok(())
    })
    .await;
    let found = event(Event::Accepted {
        instruction: "old".into(),
    });
    f.apply("a", vec![found]).await;
    assert_eq!(f.row("a").await.record.awaiting_turn, None);
}

#[tokio::test]
async fn a_conversation_that_cannot_be_read_says_so() {
    let f = Fixture::new();
    f.running("a").await;
    f.svc.chats.connect(&f.svc);
    f.svc
        .db
        .write(|tx| {
            tx.execute("UPDATE agents_chats SET body='{' WHERE id='a'", [])?;
            Ok(())
        })
        .await
        .expect("break");
    let submitted = f
        .svc
        .submit(SubmitInstruction {
            id: "a".into(),
            request_id: "r".into(),
            generation: 1,
            content: said_text("go"),
            how: SubmitHow::Send,
            trust: None,
            stop_running: false,
            confirmed: None,
        })
        .await;
    let changed = f
        .svc
        .change_queue(ChangeQueue {
            id: "a".into(),
            generation: 1,
            change: QueueChange::Pause,
            trust: None,
            stop_running: false,
            confirmed: None,
        })
        .await;
    for error in [submitted.map(|_| ()), changed.map(|_| ())] {
        let error = format!("{:?}", error.expect_err("unreadable"));
        assert!(error.contains("ChatUnreadable"), "{error}");
    }
}

#[tokio::test]
async fn an_end_after_an_earlier_stop_tells_of_the_unsent_instruction() {
    let f = Fixture::new();
    answering(&f, "a", true).await;
    f.apply("a", vec![ended("t1", TurnEnd::Interrupted)]).await;
    asked(&f, "a", "late", SubmitHow::Send).await;
    f.apply("a", vec![over(false)]).await;
    let note = f.task("a").await.attention.expect("note");
    assert_eq!(note.message, "도구가 종료되어 지시를 보내지 못했습니다");
}

#[tokio::test]
async fn a_late_steer_finished_between_turns_releases_the_reservation() {
    let f = Fixture::new();
    answering(&f, "a", false).await;
    asked(&f, "a", "second", SubmitHow::Steer { turn: "t1".into() }).await;
    asked(&f, "a", "third", SubmitHow::Queue).await;
    f.apply("a", vec![ended("t1", TurnEnd::Quiet)]).await;
    assert_eq!(
        f.instruction("second").await.state,
        InstructionState::Unknown
    );
    let accepted = Event::Accepted {
        instruction: "second".into(),
    };
    let finished = Event::Finished {
        instruction: "second".into(),
    };
    f.apply("a", vec![event(accepted), event(finished)]).await;
    assert!(f.row("a").await.record.awaiting_turn.is_none());
    assert_eq!(send_next(&f, "a").await.as_deref(), Some("third"));
}
