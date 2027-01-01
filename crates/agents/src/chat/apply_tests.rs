//! Turns, items, requests and instructions.

use super::apply::Change;
use super::apply_fixture::*;
use super::model::*;
use super::store as chats;
use super::test_fixture::Fixture;
use crate::{model::Attention, state::AgentState};
use devbox_harness::{
    adapter::{Event, FailReason, OpenFailure, TokenCount, TurnBy, TurnEnd},
    model::{
        ChatAsk, ChatFile, ChatItemBody, ChatOutput, ChatRequest, ItemStatus, NoticeCode,
        NoticeLevel, PermissionAction, ReportedSettings, RequestState,
    },
};

fn notices(items: &[TimelineItem]) -> Vec<NoticeCode> {
    items
        .iter()
        .filter_map(|item| match item.body {
            ChatItemBody::Notice { code, .. } => Some(code),
            _ => None,
        })
        .collect()
}

fn answer_text(item: &TimelineItem) -> &str {
    match &item.body {
        ChatItemBody::Answer { text, .. } => text,
        other => panic!("not an answer: {}", other.kind()),
    }
}

fn opened(version: Option<&str>) -> Change {
    event(Event::Opened {
        conversation: "c".into(),
        version: version.map(Into::into),
        replaced: false,
    })
}

#[tokio::test]
async fn an_answer_and_its_end_settle_the_task() {
    let f = Fixture::new();
    f.running("a").await;
    f.apply("a", vec![started("t"), said("k", "t", true, "")])
        .await;
    assert_eq!(f.task("a").await.state, AgentState::Running);
    f.apply("a", vec![text("k", 1, "\n\n첫 줄\n"), text("k", 2, "둘째")])
        .await;
    f.apply(
        "a",
        vec![said("k", "t", false, "\n\n첫 줄\n둘째"), completed("t")],
    )
    .await;
    let task = f.task("a").await;
    assert_eq!(task.state, AgentState::Idle);
    let note = task.attention.expect("note");
    assert_eq!(
        (note.kind.as_str(), note.message.as_str()),
        ("idle", "첫 줄")
    );
    assert_eq!(note.seq, Some(task.activity_seq));
    assert_eq!(note.request, None);
    // A whole item keeps the number of the last piece.
    assert_eq!(f.items("a").await[0].part, 2);
}

#[tokio::test]
async fn a_turn_that_ends_twice_notifies_once() {
    let f = Fixture::new();
    f.running("a").await;
    f.apply(
        "a",
        vec![
            started("t"),
            said("k", "t", false, "complete"),
            completed("t"),
        ],
    )
    .await;
    let first = f.task("a").await.attention.expect("note");
    assert_eq!(first.message, "complete");
    f.apply("a", vec![completed("t")]).await;
    assert_eq!(f.task("a").await.attention, Some(first));
}

#[tokio::test]
async fn a_failed_turn_says_why() {
    let f = Fixture::new();
    f.running("a").await;
    for (turn, reason, why) in [
        ("1", FailReason::ContextFull, "대화가 너무 길어졌습니다"),
        ("2", FailReason::UsageLimit, "사용 한도에 도달했습니다"),
        ("3", FailReason::SignIn, "로그인이 필요합니다"),
        ("4", FailReason::Network, "네트워크에 연결하지 못했습니다"),
        ("5", FailReason::Server, "서비스에 문제가 있습니다"),
        ("6", FailReason::Other, "tool words"),
    ] {
        let end = TurnEnd::Failed {
            reason,
            message: "tool words".into(),
        };
        f.apply("a", vec![started(turn), ended(turn, end)]).await;
        let task = f.task("a").await;
        let note = task.attention.expect("note");
        assert_eq!(task.state, AgentState::Idle);
        assert_eq!(note.kind, "failed");
        assert_eq!(note.message, format!("답변을 끝내지 못했습니다: {why}"));
    }
    assert_eq!(notices(&f.items("a").await), [NoticeCode::TurnFailed; 6]);
}

#[tokio::test]
async fn a_stopped_turn_says_so() {
    let f = Fixture::new();
    f.running("a").await;
    let stop = || ended("t", TurnEnd::Interrupted);
    f.apply("a", vec![started("t"), said("k", "t", true, "half")])
        .await;
    f.apply("a", vec![said("k", "t", false, "half"), stop()])
        .await;
    f.apply("a", vec![stop()]).await;
    let items = f.items("a").await;
    assert_eq!(notices(&items), [NoticeCode::TurnStopped]);
    let last = items.last().expect("row");
    assert_eq!(last.turn.as_deref(), Some("t"));
    assert_eq!(
        last.body,
        ChatItemBody::Notice {
            level: NoticeLevel::Info,
            code: NoticeCode::TurnStopped,
            text: String::new(),
        }
    );
    assert_eq!(f.task("a").await.attention, None);
    let compaction = event(Event::TurnStarted {
        turn: "q".into(),
        by: TurnBy::Tool,
        quiet: true,
    });
    f.apply("a", vec![compaction, ended("q", TurnEnd::Interrupted)])
        .await;
    assert_eq!(f.items("a").await.len(), items.len());
}

#[tokio::test]
async fn a_turn_of_the_tool_says_so_and_a_quiet_one_tells_nothing() {
    let f = Fixture::new();
    f.running("a").await;
    let turn = |turn: &str, quiet| {
        let start = event(Event::TurnStarted {
            turn: turn.into(),
            by: TurnBy::Tool,
            quiet,
        });
        if quiet {
            vec![start, completed(turn)]
        } else {
            vec![start, said("k", turn, false, "done"), completed(turn)]
        }
    };
    f.apply("a", turn("t", false)).await;
    let told = f.task("a").await.attention;
    assert!(told.is_some());
    f.apply("a", turn("q", true)).await;
    let items = f.items("a").await;
    assert_eq!(notices(&items), [NoticeCode::StartedByTool]);
    assert_eq!(items[0].turn.as_deref(), Some("t"));
    // The quiet one tells nothing and takes nothing away.
    assert_eq!(f.task("a").await.attention, told);
}

#[tokio::test]
async fn each_request_is_told_and_one_left_still_waits() {
    let f = Fixture::new();
    f.running("a").await;
    f.apply("a", vec![started("t"), approval("r1", Some("t"), "ls\n-l")])
        .await;
    let first = f.task("a").await;
    let note = first.attention.clone().expect("note");
    assert_eq!(note.message, "명령 실행을 승인해 주세요: ls");
    assert_eq!((note.kind.as_str(), note.request), ("input", Some(1)));
    f.apply("a", vec![approval("r2", Some("t"), "rm x")]).await;
    let second = f.task("a").await;
    let note = second.attention.clone().expect("note");
    assert_eq!(note.request, Some(2));
    assert_eq!(note.seq, first.attention.and_then(|a| a.seq).map(|n| n + 1));
    f.apply("a", vec![closed_request("r1")]).await;
    let task = f.task("a").await;
    assert_eq!(task.state, AgentState::Waiting);
    assert_eq!(task.attention, second.attention);
    let items = f.items("a").await;
    assert!(!items[0].open && items[1].open);
    assert!(matches!(
        &items[0].body,
        ChatItemBody::Request(ChatRequest {
            state: RequestState::Gone,
            ..
        })
    ));
    let old: Attention = serde_json::from_str(r#"{"kind":"idle","message":"m","atMs":1,"seq":1}"#)
        .expect("an earlier record");
    assert_eq!(old.request, None);
}

#[tokio::test]
async fn a_request_names_what_it_asks_for() {
    let f = Fixture::new();
    f.running("a").await;
    let file = |path: &str| ChatFile {
        path: path.into(),
        ..Default::default()
    };
    let cases = [
        (
            PermissionAction::Files,
            vec![file("a.rs"), file("b.rs"), file("c.rs")],
            "파일 변경을 승인해 주세요: a.rs 외 2개",
        ),
        (
            PermissionAction::Access,
            vec![],
            "권한을 승인해 주세요: what",
        ),
        (
            PermissionAction::Tool,
            vec![],
            "도구 사용을 승인해 주세요: what",
        ),
    ];
    let ask = |id: &str, ask| {
        let request = ChatRequest {
            id: id.into(),
            ask,
            complete: true,
            state: RequestState::Open,
            ..Default::default()
        };
        item(id, None, true, ChatItemBody::Request(request))
    };
    for (n, (action, files, expected)) in cases.into_iter().enumerate() {
        let permission = ChatAsk::Permission {
            action,
            subject: "\nwhat\nmore".into(),
            folder: None,
            files,
            reason: None,
        };
        f.apply("a", vec![ask(&format!("r{n}"), permission)]).await;
        let note = f.task("a").await.attention.expect("note");
        assert_eq!(note.message, expected);
    }
    let question = ChatAsk::Question {
        text: "어느 쪽인가요?".into(),
        fields: vec![],
        asker: None,
    };
    f.apply("a", vec![ask("q", question)]).await;
    let note = f.task("a").await.attention.expect("note");
    assert_eq!(note.message, "어느 쪽인가요?");
}

#[tokio::test]
async fn a_closed_request_takes_its_note_away() {
    let f = Fixture::new();
    f.running("a").await;
    f.apply("a", vec![started("t"), approval("r", Some("t"), "ls")])
        .await;
    assert_eq!(f.task("a").await.state, AgentState::Waiting);
    f.apply("a", vec![closed_request("r")]).await;
    let task = f.task("a").await;
    assert_eq!(task.state, AgentState::Running);
    assert_eq!(task.attention, None);
}

#[tokio::test]
async fn text_over_the_limit_stays_within_it() {
    let f = Fixture::new();
    f.running("a").await;
    let long = ChatItemBody::Command {
        command: "c".into(),
        folder: None,
        output: ChatOutput {
            text: "x".repeat(70 * 1024),
            left_out: 0,
        },
        exit_code: None,
        status: ItemStatus::Running,
    };
    f.apply("a", vec![item("k", None, true, long)]).await;
    f.apply("a", vec![text("k", 1, "tail")]).await;
    let ChatItemBody::Command { output, .. } = &f.items("a").await[0].body else {
        panic!("not a command")
    };
    assert!(output.text.len() <= 64 * 1024 && output.text.ends_with("tail"));
}

#[tokio::test]
async fn pieces_come_once_and_a_close_keeps_the_text() {
    let f = Fixture::new();
    f.running("a").await;
    f.apply("a", vec![said("k", "t", true, ""), text("k", 1, "ha")])
        .await;
    let close = event(Event::Closed {
        key: "k".into(),
        status: ItemStatus::Stopped,
    });
    let unknown = event(Event::Closed {
        key: "none".into(),
        status: ItemStatus::Done,
    });
    let pieces = vec![text("k", 1, "ha"), text("k", 2, "lf"), text("none", 1, "x")];
    f.apply("a", pieces).await;
    f.apply("a", vec![close, unknown]).await;
    let items = f.items("a").await;
    assert_eq!(items.len(), 1);
    assert_eq!(answer_text(&items[0]), "half");
    assert!(!items[0].open);
}

#[tokio::test]
async fn an_unsaid_setting_stays_and_tokens_reach_the_task() {
    let f = Fixture::new();
    f.running("a").await;
    let told = |model: Option<&str>, effort: Option<&str>| {
        event(Event::Reported(ReportedSettings {
            model: model.map(Into::into),
            effort: effort.map(Into::into),
            permission: None,
        }))
    };
    let count = TokenCount {
        input: 4,
        output: 3,
        cache_read: 2,
        cache_write: 1,
    };
    f.apply(
        "a",
        vec![told(Some("m"), None), event(Event::Tokens(count))],
    )
    .await;
    f.apply("a", vec![told(None, Some("high"))]).await;
    let record = f.row("a").await.record;
    assert_eq!(record.reported.model.as_deref(), Some("m"));
    assert_eq!(record.reported.effort.as_deref(), Some("high"));
    assert_eq!(record.tokens, Some(count));
    let tokens = f.task("a").await.tokens.expect("tokens");
    assert_eq!((tokens.input, tokens.cache_write), (4, 1));
}

#[tokio::test]
async fn an_accepted_instruction_runs_until_its_turn_opens() {
    let f = Fixture::new();
    f.running("a").await;
    f.instruct("a", "i1", InstructionState::Sending).await;
    let accepted = || {
        event(Event::Accepted {
            instruction: "i1".into(),
        })
    };
    f.apply("a", vec![accepted()]).await;
    let row = f.row("a").await;
    assert_eq!(row.record.awaiting_turn.as_deref(), Some("i1"));
    assert_eq!(f.task("a").await.state, AgentState::Running);
    assert_eq!(f.instruction("i1").await.state, InstructionState::Accepted);
    let items = f.items("a").await;
    assert_eq!(
        items[0].body,
        ChatItemBody::User {
            text: "go on".into(),
            instruction: Some("i1".into()),
            images: vec![],
        }
    );
    assert_eq!(items[0].turn, None);
    f.apply("a", vec![started("t"), accepted()]).await;
    let row = f.row("a").await;
    assert_eq!(row.record.awaiting_turn, None);
    let items = f.items("a").await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].turn.as_deref(), Some("t"));
}

#[tokio::test]
async fn an_instruction_is_refused_returned_or_finished() {
    let f = Fixture::new();
    f.running("a").await;
    for id in ["no", "back", "done"] {
        f.instruct("a", id, InstructionState::Sending).await;
    }
    f.apply(
        "a",
        vec![
            event(Event::Refused {
                instruction: "no".into(),
                message: "why\u{1b}[0m".into(),
            }),
            event(Event::Returned {
                instruction: "back".into(),
            }),
            event(Event::Accepted {
                instruction: "done".into(),
            }),
        ],
    )
    .await;
    assert!(f.row("a").await.record.awaiting_turn.is_some());
    f.apply(
        "a",
        vec![event(Event::Finished {
            instruction: "done".into(),
        })],
    )
    .await;
    let refused = f.instruction("no").await;
    assert_eq!(refused.state, InstructionState::Refused);
    let reason = refused.stored.and_then(|stored| stored.reason);
    assert_eq!(reason.as_deref(), Some("why"));
    assert_eq!(f.instruction("back").await.state, InstructionState::Queued);
    assert_eq!(
        f.instruction("done").await.state,
        InstructionState::Accepted
    );
    assert_eq!(f.row("a").await.record.awaiting_turn, None);
    let task = f.task("a").await;
    assert_eq!((task.state, task.attention), (AgentState::Idle, None));
}

#[tokio::test]
async fn a_finished_answer_remembers_the_version() {
    let f = Fixture::new();
    f.starting("a").await;
    f.apply("a", vec![started("0"), completed("0")]).await;
    let worked = async || {
        f.svc
            .db
            .read(|tx| {
                let mut all =
                    tx.prepare("SELECT tool||' '||version||' '||at_ms FROM agents_tool_worked")?;
                all.query_map([], |row| row.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .await
            .expect("worked")
    };
    assert!(worked().await.is_empty(), "a conversation of no version");
    f.apply(
        "a",
        vec![opened(Some("1.0.0")), started("1"), completed("1")],
    )
    .await;
    assert_eq!(worked().await, ["codex 1.0.0 7"]);
    let later = Change::Event {
        at_ms: 99,
        event: Event::TurnEnded {
            turn: "2".into(),
            end: TurnEnd::Completed,
        },
    };
    f.apply("a", vec![started("2"), later]).await;
    assert_eq!(worked().await, ["codex 1.0.0 7"]);
    f.svc
        .db
        .write(|tx| tx.execute("DELETE FROM agents_tool_worked", []))
        .await
        .expect("forget");
    let failed = TurnEnd::Failed {
        reason: FailReason::Other,
        message: "x".into(),
    };
    f.apply("a", vec![started("3"), ended("3", failed)]).await;
    assert!(worked().await.is_empty());
}

#[tokio::test]
async fn a_notice_before_the_opening_is_kept() {
    let f = Fixture::new();
    let notice = || {
        let body = ChatItemBody::Notice {
            level: NoticeLevel::Warning,
            code: NoticeCode::Tool,
            text: "w".into(),
        };
        item("w", None, false, body)
    };
    let refused = event(Event::OpenFailed(OpenFailure::SignIn));
    for (id, then) in [("yes", opened(None)), ("no", refused)] {
        f.starting(id).await;
        f.apply(id, vec![notice()]).await;
        f.apply(id, vec![then]).await;
        assert_eq!(notices(&f.items(id).await), [NoticeCode::Tool], "{id}");
    }
    assert_eq!(f.task("yes").await.state, AgentState::Idle);
    let failed = f.task("no").await;
    assert_eq!(failed.reason.as_deref(), Some("open_failed"));
    let note = failed.attention.expect("note");
    assert_eq!(note.message, "대화를 시작하지 못했습니다");
    assert_eq!(note.request, None);
}

#[tokio::test]
async fn a_new_conversation_starts_at_zero() {
    let f = Fixture::new();
    f.chat("seed", AgentState::Idle).await;
    let record = ChatRecord {
        tool: "codex".into(),
        process: ChatProcess::Starting,
        ..Default::default()
    };
    let new = async |id: &str, instruction: &str, text: &str| {
        let (id, instruction, text) = (id.to_owned(), instruction.to_owned(), text.to_owned());
        let record = record.clone();
        let task = super::test_fixture::task(&id, "chat", AgentState::Preparing);
        f.svc
            .db
            .write(move |tx| {
                crate::store::put(tx, &task)?;
                chats::new_chat(tx, &id, &record, Some((&instruction, &text)))
            })
            .await
    };
    new("a", "i1", "시작").await.expect("new");
    new("b", "i2", "").await.expect("new");
    assert!(new("c", "i1", "남의 번호").await.is_err());
    let row = f.row("a").await;
    assert_eq!(
        (row.generation, row.record.process),
        (0, ChatProcess::Starting)
    );
    let (waiting, rows) = f
        .svc
        .db
        .read(|tx| {
            Ok((
                chats::waiting(tx, "a")?,
                [chats::unfinished(tx, "a")?, chats::unfinished(tx, "b")?],
            ))
        })
        .await
        .expect("instructions");
    assert_eq!(waiting, (1, false));
    assert_eq!((rows[0].len(), rows[1].len()), (1, 0));
    assert_eq!(rows[0][0].state, InstructionState::Queued);
    // The other conversation's id is told apart from a broken database.
    let (refused, _) = f
        .svc
        .db
        .write(|tx| {
            tx.execute("DELETE FROM agents_chats WHERE id='b'", [])?;
            let record = ChatRecord::default();
            let again = chats::new_chat(tx, "b", &record, Some(("i1", "x")));
            Ok(matches!(
                again,
                Err(rusqlite::Error::StatementChangedRows(0))
            ))
        })
        .await
        .expect("write");
    assert!(refused);
}

#[tokio::test]
async fn completed_without_answer_has_no_notification_or_new_result() {
    let f = Fixture::new();
    f.running("a").await;
    f.apply("a", vec![started("t"), completed("t")]).await;
    assert!(f.task("a").await.attention.is_none());
    assert!(
        f.svc
            .attention(crate::ListAgents::default())
            .await
            .expect("inbox")
            .items
            .is_empty()
    );
}
