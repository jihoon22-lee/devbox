//! Made events and host records, given to `apply` as the actor gives them.

use super::apply::{Change, Reached, apply};
use super::model::*;
use super::store::{self as chats, InstructionRow};
use super::test_fixture::Fixture;
use crate::{model::AgentTask, state::AgentState};
use devbox_harness::{
    adapter::{ChatContent, Event, ItemUpdate, TurnBy, TurnEnd},
    client::Received,
    model::{ChatAsk, ChatItemBody, ChatRequest, PermissionAction, RequestState},
    wire::Entry,
};

pub(super) fn event(event: Event) -> Change {
    Change::Event { at_ms: 7, event }
}

pub(super) fn record(seq: u64, entry: Entry, body: &str) -> Received {
    Received {
        seq,
        at_ms: 7,
        entry,
        body: body.as_bytes().to_vec(),
    }
}

pub(super) fn item(key: &str, turn: Option<&str>, open: bool, body: ChatItemBody) -> Change {
    event(Event::Item(ItemUpdate {
        key: key.into(),
        turn: turn.map(Into::into),
        open,
        body,
    }))
}

pub(super) fn said(key: &str, turn: &str, open: bool, text: &str) -> Change {
    let body = ChatItemBody::Answer {
        text: text.into(),
        questions: vec![],
    };
    item(key, Some(turn), open, body)
}

pub(super) fn text(key: &str, part: u32, text: &str) -> Change {
    Change::Text {
        key: key.into(),
        part,
        text: text.into(),
    }
}

pub(super) fn started(turn: &str) -> Change {
    event(Event::TurnStarted {
        turn: turn.into(),
        by: TurnBy::User,
        quiet: false,
    })
}

pub(super) fn ended(turn: &str, end: TurnEnd) -> Change {
    event(Event::TurnEnded {
        turn: turn.into(),
        end,
    })
}

pub(super) fn completed(turn: &str) -> Change {
    ended(turn, TurnEnd::Completed)
}

pub(super) fn approval(id: &str, turn: Option<&str>, subject: &str) -> Change {
    let request = ChatRequest {
        id: id.into(),
        ask: ChatAsk::Permission {
            action: PermissionAction::Command,
            subject: subject.into(),
            folder: None,
            files: vec![],
            reason: None,
        },
        complete: true,
        state: RequestState::Open,
        ..Default::default()
    };
    item(id, turn, true, ChatItemBody::Request(Box::new(request)))
}

pub(super) fn closed_request(id: &str) -> Change {
    event(Event::RequestClosed { request: id.into() })
}

pub(super) fn over(asked: bool) -> Change {
    Change::Over { at_ms: 9, asked }
}

impl Fixture {
    /// A conversation whose tool runs and is idle.
    pub(super) async fn running(&self, id: &str) {
        self.chat(id, AgentState::Idle).await;
        self.write(id, |_, chat, _| {
            chat.record.started = true;
            Ok(())
        })
        .await;
    }

    /// A conversation whose tool is being started.
    pub(super) async fn starting(&self, id: &str) {
        self.chat(id, AgentState::Preparing).await;
        self.write(id, |_, chat, _| {
            chat.record.process = ChatProcess::Starting;
            Ok(())
        })
        .await;
    }

    pub(super) async fn apply(&self, id: &str, changes: Vec<Change>) {
        self.write(id, move |tx, chat, task| {
            apply(tx, chat, task, changes).expect("apply");
            Ok(())
        })
        .await;
    }

    /// As the actor: the changes of a record count only when its number is new.
    pub(super) async fn feed(&self, id: &str, script: &[(Received, Vec<Change>)]) {
        let script = script.to_vec();
        self.write(id, move |tx, chat, task| {
            let mut reached = Reached::of(chat);
            let mut changes = vec![];
            for (entry, of) in &script {
                let new = entry.seq > reached.seq;
                let inputs = reached.take(entry);
                assert!(new || inputs.is_empty());
                if new {
                    changes.extend(of.iter().cloned());
                }
            }
            chat.applied_seq = reached.seq;
            chat.record.written = reached.written;
            apply(tx, chat, task, changes).expect("apply");
            Ok(())
        })
        .await;
    }

    pub(super) async fn instruct(&self, id: &str, instruction: &str, state: InstructionState) {
        let row = InstructionRow {
            id: instruction.into(),
            place: 1,
            state,
            version: 1,
            hash: "hash".into(),
            stored: Some(StoredInstruction {
                by_parent: false,
                content: ChatContent::Text {
                    text: "go on".into(),
                    images: vec![],
                },
                reason: None,
                at_ms: 1,
                in_tool: false,
                sent_with: None,
                sent_ms: None,
            }),
        };
        self.write(id, move |tx, chat, _| {
            chats::put_instruction(tx, chat, &row)
        })
        .await;
    }

    pub(super) async fn instruction(&self, id: &str) -> InstructionRow {
        let id = id.to_owned();
        self.svc
            .db
            .read(move |tx| chats::instruction(tx, &id))
            .await
            .expect("read")
            .expect("instruction")
            .1
    }

    pub(super) async fn items(&self, id: &str) -> Vec<TimelineItem> {
        let request = GetTimeline {
            resume: vec![],
            id: id.into(),
            before: None,
            after_change: None,
            limit: None,
        };
        self.svc.timeline(request).await.expect("timeline").items
    }

    pub(super) async fn task(&self, id: &str) -> AgentTask {
        self.svc.get(id).await.expect("task")
    }
}
