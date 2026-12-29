use super::model::*;
use super::store::{self as chats, InstructionRow};
use super::test_fixture::{Fixture, answer, task};
use super::*;
use crate::{model::*, service::Result, state::AgentState, store, tracker::Binding};
use devbox_core::HubMessage;
use devbox_harness::adapter::ChatContent;
use serde_json::json;

#[path = "pending_cost_tests.rs"]
mod pending_cost;

fn page(id: &str) -> GetTimeline {
    GetTimeline {
        resume: vec![],
        id: id.into(),
        before: None,
        after_change: None,
        limit: None,
    }
}

fn instruction(id: &str, state: InstructionState) -> InstructionRow {
    InstructionRow {
        id: id.into(),
        place: 1,
        state,
        version: 1,
        hash: "hash".into(),
        stored: Some(StoredInstruction {
            by_parent: false,
            content: ChatContent::Text {
                text: "go".into(),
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
async fn a_key_written_again_keeps_its_row_and_position() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    let places = f
        .write("a", |tx, chat, _| {
            let first = chats::put_item(tx, chat, "k", true, &answer("one"))?;
            let other = chats::put_item(tx, chat, "l", false, &answer("two"))?;
            let again = chats::put_item(tx, chat, "k", false, &answer("three"))?;
            Ok((first, other, again))
        })
        .await;
    assert_eq!(places, (1, 2, 1));
    let read = f.svc.timeline(page("a")).await.expect("timeline");
    assert_eq!(read.change, 3);
    assert!(!read.more);
    assert_eq!(read.items.len(), 2);
    assert_eq!(read.items[0].body, answer("three").item);
    assert!(!read.items[0].open);
    assert_eq!(f.row("a").await.change, 3);
}

#[tokio::test]
async fn rows_closed_together_are_each_read_once_across_pages() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    f.write("a", |tx, chat, _| {
        for key in ["x", "y", "z"] {
            chats::put_item(tx, chat, key, true, &answer(key))?;
        }
        Ok(())
    })
    .await;
    f.write("a", |tx, chat, _| {
        for key in ["x", "y", "z"] {
            chats::put_item(tx, chat, key, false, &answer(key))?;
        }
        Ok(())
    })
    .await;
    let mut after = 3;
    let mut seen = vec![];
    loop {
        let read = f
            .svc
            .timeline(GetTimeline {
                after_change: Some(after),
                limit: Some(2),
                ..page("a")
            })
            .await
            .expect("timeline");
        seen.extend(read.items.iter().map(|item| item.position));
        after = read.change;
        if !read.more {
            break;
        }
    }
    assert_eq!(seen, [1, 2, 3]);
    assert_eq!(after, 6);
}

#[tokio::test]
async fn a_closed_task_and_an_old_generation_are_over() {
    let f = Fixture::new();
    f.chat("closed", AgentState::Closed).await;
    f.chat("live", AgentState::Running).await;
    for (id, generation) in [("closed", 1), ("live", 0), ("live", 2)] {
        let before = f.dump(id).await;
        let written = f
            .svc
            .chat_write(id, generation, |tx, chat, task| {
                task.reason = Some("changed".into());
                chats::put_item(tx, chat, "k", false, &answer("late")).expect("item");
                Ok(())
            })
            .await
            .expect("chat_write");
        assert!(matches!(written, ChatWrite::Over), "{id} {generation}");
        assert_eq!(f.dump(id).await, before);
    }
}

#[tokio::test]
async fn a_title_changed_while_the_conversation_is_written_stays() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    let (inside, entered) = tokio::sync::oneshot::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let svc = f.svc.clone();
    let writing = tokio::spawn(async move {
        svc.chat_write("a", 1, move |_, _, task| {
            inside.send(()).expect("test waits");
            released.recv().expect("released");
            task.state = AgentState::Idle;
            Ok(())
        })
        .await
        .map(|written| matches!(written, ChatWrite::Done(())))
    });
    entered.await.expect("inside");
    let svc = f.svc.clone();
    let renaming = tokio::spawn(async move {
        svc.update("a", |task| {
            task.title = "새 제목".into();
            true
        })
        .await
        .map(|_| ())
    });
    tokio::task::yield_now().await;
    release.send(()).expect("writer waits");
    assert!(writing.await.expect("joined").expect("written"));
    renaming.await.expect("joined").expect("renamed");
    let task = f.svc.get("a").await.expect("task");
    assert_eq!(task.title, "새 제목");
    assert_eq!(task.state, AgentState::Idle);
    // The next write reads the title again and keeps it.
    f.write("a", |_, _, task| {
        task.state = AgentState::Running;
        Ok(())
    })
    .await;
    assert_eq!(f.svc.get("a").await.expect("task").title, "새 제목");
}

#[tokio::test]
async fn the_open_items_are_found_by_their_index() {
    let f = Fixture::new();
    let plan = f
        .svc
        .db
        .read(|tx| {
            let mut statement = tx.prepare(&format!("EXPLAIN QUERY PLAN {}", chats::OPEN_ITEMS))?;
            statement
                .query_map(["a"], |row| row.get::<_, String>(3))?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .await
        .expect("plan");
    assert!(
        plan.iter().any(|line| line.contains("agents_items_open")),
        "{plan:?}"
    );
}

#[tokio::test]
async fn an_instruction_alone_raises_the_head_and_announces_once() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    f.write("a", |_, _, _| Ok(())).await;
    let head = f.row("a").await.record.head;
    let mut timeline = f.svc.hub.subscribe("agents.timeline_changed");
    let mut tasks = f.svc.hub.subscribe("agents.changed");
    f.write("a", |tx, chat, _| {
        chats::put_instruction(tx, chat, &instruction("i1", InstructionState::Queued))
    })
    .await;
    assert!(f.row("a").await.record.head > head);
    let Some(HubMessage::Event { payload, .. }) = timeline.recv().await else {
        panic!("no timeline event")
    };
    let payload: serde_json::Value = serde_json::from_str(&payload).expect("payload");
    assert_eq!(payload["id"], "a");
    assert_eq!(payload["change"], 0);
    assert_eq!(payload["head"], json!(f.row("a").await.record.head));
    assert!(matches!(tasks.recv().await, Some(HubMessage::Event { .. })));
    let summary = f.svc.get("a").await.expect("task").chat.expect("summary");
    assert_eq!((summary.waiting, summary.unknown), (1, false));
    // Nothing else follows, and a write that changes nothing says nothing.
    f.write("a", |_, _, _| Ok(())).await;
    let quiet = std::time::Duration::from_millis(50);
    assert!(tokio::time::timeout(quiet, timeline.recv()).await.is_err());
    assert!(tokio::time::timeout(quiet, tasks.recv()).await.is_err());

    f.write("a", |tx, chat, _| {
        chats::put_instruction(tx, chat, &instruction("i1", InstructionState::Unknown))
    })
    .await;
    let summary = f.svc.get("a").await.expect("task").chat.expect("summary");
    assert_eq!((summary.waiting, summary.unknown), (0, true));
    let (found, unfinished) = f
        .svc
        .db
        .read(|tx| Ok((chats::instruction(tx, "i1")?, chats::unfinished(tx, "a")?)))
        .await
        .expect("instructions");
    let expected = instruction("i1", InstructionState::Unknown);
    assert_eq!(found, Some(("a".to_owned(), expected.clone())));
    assert_eq!(unfinished, [expected]);
}

#[tokio::test]
async fn a_new_attention_is_announced_after_the_commit() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    let mut attention = f.svc.hub.subscribe("agents.attention");
    f.write("a", |_, _, task| {
        task.state = AgentState::Waiting;
        task.attention = Some(Attention {
            kind: "input".into(),
            message: "승인".into(),
            at_ms: 1,
            seq: Some(1),
            previous_idle: None,
            request: None,
        });
        Ok(())
    })
    .await;
    assert!(matches!(
        attention.recv().await,
        Some(HubMessage::Event { .. })
    ));
    f.write("a", |_, chat, _| {
        chat.record.written = 1;
        Ok(())
    })
    .await;
    let quiet = std::time::Duration::from_millis(50);
    assert!(tokio::time::timeout(quiet, attention.recv()).await.is_err());
}

#[tokio::test]
async fn a_panic_writes_nothing_and_the_next_write_works() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    let before = f.dump("a").await;
    let written = f
        .svc
        .chat_write::<()>("a", 1, |tx, chat, task| {
            task.reason = Some("half".into());
            chats::put_item(tx, chat, "k", false, &answer("half")).expect("item");
            panic!("PRIVATE-text")
        })
        .await
        .expect("chat_write");
    assert!(matches!(written, ChatWrite::Panicked));
    assert_eq!(f.dump("a").await, before);
    f.write("a", |tx, chat, _| {
        chats::put_item(tx, chat, "k", false, &answer("whole"))
    })
    .await;
    assert_eq!(f.row("a").await.change, 1);
}

#[tokio::test]
async fn an_unreadable_conversation_only_marks_the_summary() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    f.write("a", |tx, chat, _| {
        chats::put_item(tx, chat, "k", false, &answer("kept"))
    })
    .await;
    f.svc
        .db
        .write(|tx| tx.execute("UPDATE agents_chats SET body='{' WHERE id='a'", []))
        .await
        .expect("break");
    let before = f.svc.get("a").await.expect("task");
    let mut tasks = f.svc.hub.subscribe("agents.changed");
    for _ in 0..2 {
        let written = f
            .svc
            .chat_write("a", 1, |_, _, _| -> Result<()> { panic!("not called") })
            .await
            .expect("chat_write");
        assert!(matches!(written, ChatWrite::Unreadable));
    }
    let mut expected = before;
    expected.chat.as_mut().expect("summary").process = ChatProcess::Unknown;
    assert_eq!(f.svc.get("a").await.expect("task"), expected);
    assert!(matches!(tasks.recv().await, Some(HubMessage::Event { .. })));
    let quiet = std::time::Duration::from_millis(50);
    assert!(tokio::time::timeout(quiet, tasks.recv()).await.is_err());
    let old = f
        .svc
        .chat_write("a", 2, |_, _, _| Ok(()))
        .await
        .expect("chat_write");
    assert!(matches!(old, ChatWrite::Over));
    assert_eq!(
        f.svc
            .timeline(page("a"))
            .await
            .expect("timeline")
            .items
            .len(),
        1
    );
}

#[tokio::test]
async fn chats_are_not_reconciled_as_terminals() {
    let f = Fixture::new();
    f.chat("idle", AgentState::Idle).await;
    f.chat("running", AgentState::Running).await;
    f.svc
        .db
        .write(|tx| {
            store::put(tx, &task("cli", "cli", AgentState::Running))?;
            store::put_binding(tx, "cli", &Binding::new(0))
        })
        .await
        .expect("command-line task");
    let (open, active, idle) = f
        .svc
        .db
        .read(|tx| {
            let ids = |tasks: Vec<AgentTask>| tasks.into_iter().map(|t| t.id).collect::<Vec<_>>();
            Ok((
                ids(store::open_tasks(tx)?),
                ids(store::active_watch_tasks(tx)?),
                store::IdleCursor::default().next(tx)?.map(|next| next.1.id),
            ))
        })
        .await
        .expect("watch queries");
    assert_eq!(open, ["cli"]);
    assert_eq!(active, ["cli"]);
    assert_eq!(idle, None);
    f.svc.reconcile().await.expect("reconcile");
    for (id, state) in [
        ("idle", AgentState::Idle),
        ("running", AgentState::Running),
        ("cli", AgentState::Failed),
    ] {
        assert_eq!(f.svc.get(id).await.expect("task").state, state, "{id}");
    }
}

/// `AgentTask` as v1.0.5 declares it. Its CLI and MCP read a task list into this.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
struct OlderTask {
    id: String,
    project_id: String,
    title: String,
    profile: String,
    base_branch: String,
    branch: Option<String>,
    worktree_path: Option<String>,
    workdir: String,
    session_id: Option<String>,
    terminal_id: Option<String>,
    #[serde(default)]
    tool_exited: bool,
    state: AgentState,
    reason: Option<String>,
    attention: Option<Attention>,
    port: u16,
    prompt: String,
    follow_ups: Vec<FollowUp>,
    tokens: Option<Tokens>,
    #[serde(default)]
    tokens_truncated: bool,
    #[serde(default)]
    activity_seq: u64,
    pr_url: Option<String>,
    closed_how: Option<crate::state::CloseHow>,
    created_ms: i64,
    updated_ms: i64,
    closed_ms: Option<i64>,
    #[serde(default)]
    closed_commits: Option<u32>,
    #[serde(default)]
    closed_head_oid: Option<String>,
    #[serde(default)]
    closed_merge_oid: Option<String>,
    #[serde(default)]
    cleanup_error: Option<String>,
    #[serde(default)]
    starting_since_ms: Option<i64>,
    #[serde(default)]
    first_instruction: Option<FirstInstruction>,
}

#[tokio::test]
async fn an_older_client_reads_a_chat_in_the_list() {
    let f = Fixture::new();
    f.chat("a", AgentState::Idle).await;
    f.write("a", |_, _, _| Ok(())).await;
    let list = f.svc.list(ListAgents::default()).await.expect("list");
    let answer = serde_json::to_value(&list).expect("answer");
    assert_eq!(answer["items"][0]["mode"], "chat");
    assert_eq!(answer["items"][0]["chat"]["process"], "on");
    let tasks: Vec<OlderTask> =
        serde_json::from_value(answer["items"].clone()).expect("v1.0.5 reads it");
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].id, "a");
    assert_eq!(tasks[0].terminal_id, None);
}

#[tokio::test]
async fn an_unreadable_instruction_body_hides_neither_the_row_nor_the_others() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    f.write("a", |tx, chat, _| {
        for (id, place) in [("i1", 1), ("i2", 2), ("i3", 3)] {
            let row = InstructionRow {
                place,
                ..instruction(id, InstructionState::Sending)
            };
            chats::put_instruction(tx, chat, &row)?;
        }
        // A content this version does not know, as a later one could store.
        tx.execute(
            "UPDATE agents_instructions SET body='{\"content\":{\"type\":\"later\"}}' WHERE id='i2'",
            [],
        )
    })
    .await;
    let rows = f
        .svc
        .db
        .read(|tx| chats::unfinished(tx, "a"))
        .await
        .expect("all three");
    let ids: Vec<_> = rows.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, ["i1", "i2", "i3"]);
    assert!(rows[0].stored.is_some() && rows[2].stored.is_some());
    assert_eq!(rows[1].stored, None);
    let mut broken = rows[1].clone();
    broken.state = InstructionState::Unknown;
    broken.version = 2;
    let row = broken.clone();
    f.write("a", move |tx, chat, _| {
        chats::put_instruction(tx, chat, &row)
    })
    .await;
    let (found, body) = f
        .svc
        .db
        .read(|tx| {
            let body: String = tx.query_row(
                "SELECT body FROM agents_instructions WHERE id='i2'",
                [],
                |row| row.get(0),
            )?;
            Ok((chats::instruction(tx, "i2")?, body))
        })
        .await
        .expect("the broken one");
    assert_eq!(found, Some(("a".to_owned(), broken)));
    assert_eq!(body, "{\"content\":{\"type\":\"later\"}}");
}

#[tokio::test]
async fn an_instruction_of_another_conversation_is_not_overwritten() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    f.chat("b", AgentState::Running).await;
    f.write("a", |tx, chat, _| {
        chats::put_instruction(tx, chat, &instruction("i1", InstructionState::Queued))
    })
    .await;
    // The first write of a conversation gives its task the summary.
    f.write("b", |_, _, _| Ok(())).await;
    let before = (f.dump("a").await, f.dump("b").await);
    f.write("b", |tx, chat, _| {
        let head = chat.record.head;
        for stored in [true, false] {
            let mut row = instruction("i1", InstructionState::Unknown);
            row.stored = row.stored.filter(|_| stored);
            assert!(chats::put_instruction(tx, chat, &row).is_err(), "{stored}");
        }
        assert_eq!(chat.record.head, head);
        Ok(())
    })
    .await;
    assert_eq!((f.dump("a").await, f.dump("b").await), before);
}

#[tokio::test]
async fn an_item_that_cannot_be_read_is_closed_without_touching_its_body() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    f.write("a", |tx, chat, _| {
        chats::put_item(tx, chat, "k", true, &answer("kept"))?;
        tx.execute("UPDATE agents_items SET body='{\"later\":1}'", [])
    })
    .await;
    let closed = f
        .write("a", |tx, chat, _| {
            Ok((
                chats::close_item(tx, chat, "k")?,
                chats::close_item(tx, chat, "k")?,
                chats::close_item(tx, chat, "none")?,
            ))
        })
        .await;
    assert_eq!(closed, (true, false, false));
    let row: (i64, i64, bool, String, String) = f
        .svc
        .db
        .read(|tx| {
            tx.query_row(
                "SELECT position,change,open,kind,body FROM agents_items",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
        })
        .await
        .expect("row");
    assert_eq!(row, (1, 2, false, "answer".into(), "{\"later\":1}".into()));
    assert_eq!(f.row("a").await.change, 2);
}

#[tokio::test]
async fn an_unreadable_adapter_state_makes_the_conversation_unreadable() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    f.svc
        .db
        .write(|tx| tx.execute("UPDATE agents_chats SET adapter='{' WHERE id='a'", []))
        .await
        .expect("break");
    let written = f
        .svc
        .chat_write("a", 1, |_, _, _| -> Result<()> { panic!("not called") })
        .await
        .expect("chat_write");
    assert!(matches!(written, ChatWrite::Unreadable));
    let summary = f.svc.get("a").await.expect("task").chat.expect("summary");
    assert_eq!(summary.process, ChatProcess::Unknown);
}

#[tokio::test]
async fn a_failed_write_is_rolled_back_and_announces_nothing() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    let before = f.dump("a").await;
    let mut tasks = f.svc.hub.subscribe("agents.changed");
    let mut timeline = f.svc.hub.subscribe("agents.timeline_changed");
    let failed = f
        .svc
        .chat_write("a", 1, |tx, chat, task| -> Result<()> {
            task.reason = Some("half".into());
            chats::put_item(tx, chat, "k", false, &answer("half")).expect("item");
            Err(AgentsError::InvalidInput.into())
        })
        .await;
    assert!(matches!(
        failed,
        Err(devbox_protocol::Fail::Domain(AgentsError::InvalidInput))
    ));
    assert_eq!(f.dump("a").await, before);
    let quiet = std::time::Duration::from_millis(50);
    assert!(tokio::time::timeout(quiet, tasks.recv()).await.is_err());
    assert!(tokio::time::timeout(quiet, timeline.recv()).await.is_err());
}
