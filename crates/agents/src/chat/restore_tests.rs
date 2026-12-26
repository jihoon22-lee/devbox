//! The table of what is found of a conversation when the daemon starts.

use super::model::*;
use super::restore::{Answers, Then, left_half_made, start_wait, then};
use super::store::{self as chats, InstructionRow};
use super::test_fixture::Fixture;
use crate::state::AgentState;
use devbox_harness::adapter::ChatContent;
use std::time::Duration;

const ID: &str = "a00000000000000000000000000000001";

fn hello(last_write: u64) -> Answers {
    Answers::Hello {
        last_write,
        readable: true,
    }
}

const ALL: [ChatProcess; 4] = [
    ChatProcess::Off,
    ChatProcess::Starting,
    ChatProcess::On,
    ChatProcess::Unknown,
];

#[test]
fn a_host_that_answers_is_gone_on_with() {
    for process in [ChatProcess::Starting, ChatProcess::On, ChatProcess::Unknown] {
        assert_eq!(then(process, 3, hello(3)), Then::GoOn, "{process:?}");
        assert_eq!(then(process, 3, hello(2)), Then::GoOn, "{process:?}");
    }
    assert_eq!(then(ChatProcess::Off, 3, hello(3)), Then::Confirm);
}

#[test]
fn a_database_older_than_its_host_does_not_go_on() {
    for process in ALL {
        assert_eq!(then(process, 3, hello(4)), Then::EndAsStale, "{process:?}");
    }
}

#[test]
fn a_host_this_version_cannot_speak_to_is_unknown() {
    let unread = Answers::Hello {
        last_write: 0,
        readable: false,
    };
    for process in ALL {
        assert_eq!(then(process, 0, Answers::Refused), Then::Unknown);
    }
    assert_eq!(then(ChatProcess::On, 0, unread), Then::Unknown);
    assert_eq!(then(ChatProcess::Off, 0, unread), Then::Confirm);
    assert_eq!(then(ChatProcess::On, 0, Answers::Silent), Then::Again);
}

#[test]
fn a_missing_host_depends_on_what_is_stored() {
    let gone = |process| then(process, 1, Answers::Nobody);
    assert_eq!(gone(ChatProcess::Off), Then::Nothing);
    assert_eq!(gone(ChatProcess::Starting), Then::AwaitStart);
    assert_eq!(gone(ChatProcess::On), Then::SuddenEnd);
    assert_eq!(gone(ChatProcess::Unknown), Then::SuddenEnd);
}

#[test]
fn only_generation_0_that_is_starting_was_left_half_made() {
    assert!(left_half_made(0, ChatProcess::Starting));
    assert!(!left_half_made(1, ChatProcess::Starting));
    assert!(!left_half_made(0, ChatProcess::Off));
}

#[test]
fn a_start_is_waited_for_longer_with_a_sign_of_it() {
    let long = Duration::from_secs(10);
    assert_eq!(start_wait(true, false), long);
    assert_eq!(start_wait(false, true), long);
    assert_eq!(start_wait(false, false), Duration::from_secs(1));
}

fn queued(id: &str, place: i64) -> InstructionRow {
    InstructionRow {
        id: id.into(),
        place,
        state: InstructionState::Queued,
        version: 1,
        hash: String::new(),
        stored: Some(StoredInstruction {
            by_parent: false,
            content: ChatContent::Text {
                text: id.into(),
                images: vec![],
            },
            reason: None,
            at_ms: 1,
            in_tool: false,
            sent_with: None,
            sent_ms: None,
        }),
    }
}

#[tokio::test]
async fn a_start_without_delegation_work_keeps_the_database_revision() {
    let f = Fixture::new();
    let before = f.svc.db.rev();
    f.svc.restore_chats().await.expect("restore");
    assert_eq!(f.svc.db.rev(), before);
}

#[tokio::test]
async fn a_start_stops_what_waits_also_without_a_process() {
    let f = Fixture::new();
    f.chat(ID, AgentState::Idle).await;
    f.write(ID, |tx, chat, _| {
        chat.record.process = ChatProcess::Off;
        chats::put_instruction(tx, chat, &queued("reserved", 1))?;
        chats::put_instruction(tx, chat, &queued("direct", 2))?;
        chat.record.direct = Some("direct".into());
        Ok(())
    })
    .await;
    f.svc.restore_chats().await.expect("restore");
    let record = f.row(ID).await.record;
    assert_eq!(record.paused, Some(PauseReason::Restarted));
    assert_eq!(record.direct, None);
    let order: Vec<_> = f
        .svc
        .db
        .read(|tx| chats::unfinished(tx, ID))
        .await
        .expect("instructions")
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(order, ["direct", "reserved"]);
}
