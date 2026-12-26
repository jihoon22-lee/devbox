//! Who has a conversation, and what is said of a past one. A new task that carries one on is in
//! `crates/cli/tests/chat_past.rs`.

use crate::{
    chat::{
        model::{ChatFailure, ChatProcess, ChatRecord},
        store::{self as chats, ChatRow},
        test_fixture::{Fixture, task},
    },
    history::{DeleteHistory, KeptHistory, KeptReason},
    model::{AgentMode, AgentTask, GetAgent},
    past::{CarryOn, PastReason, PastTask, TaskRef, holder, last_user},
    state::AgentState,
    store,
    tracker::Binding,
};
use devbox_harness::adapter::{Conversation, OpenFailure, rpc::Record};
use std::process::{Child, Command, Stdio};

/// A task that ended at `at`, or one that is open.
pub(crate) fn talk(id: &str, at: Option<i64>) -> AgentTask {
    let state = at.map_or(AgentState::Idle, |_| AgentState::Closed);
    AgentTask {
        title: format!("제목 {id}"),
        closed_ms: at,
        ..task(id, "chat", state)
    }
}

/// The same after it moved to a terminal, whose program now has the conversation `session`.
pub(crate) fn moved(id: &str, at: Option<i64>, session: &str) -> AgentTask {
    AgentTask {
        mode: AgentMode::Cli,
        was_chat: true,
        session_id: Some(session.into()),
        ..talk(id, at)
    }
}

pub(crate) fn had(tool: &str, conversation: &str) -> Option<ChatRecord> {
    Some(ChatRecord {
        tool: tool.into(),
        process: ChatProcess::Off,
        conversation: Some(Conversation {
            id: conversation.into(),
            used: true,
        }),
        ..Default::default()
    })
}

pub(crate) async fn put(f: &Fixture, task: AgentTask, record: Option<ChatRecord>) {
    let written = f.svc.db.write(move |tx| {
        store::put(tx, &task)?;
        store::put_binding(tx, &task.id, &Binding::new(0))?;
        let Some(record) = record else { return Ok(()) };
        insert_chat(tx, &task.id, record)
    });
    written.await.expect("owned write");
}

pub(crate) fn insert_chat(
    tx: &rusqlite::Transaction<'_>,
    id: &str,
    record: ChatRecord,
) -> rusqlite::Result<()> {
    chats::insert(
        tx,
        &ChatRow {
            id: id.into(),
            generation: 1,
            applied_seq: 0,
            change: 0,
            record,
            adapter: None,
        },
    )
}

async fn past(f: &Fixture, id: &str) -> PastTask {
    f.svc.past(GetAgent { id: id.into() }).await.expect("past")
}

#[tokio::test]
async fn one_open_task_has_a_conversation() {
    let f = Fixture::new();
    put(&f, talk("talk", None), had("synthetic", "one")).await;
    put(&f, talk("mine", None), had("registered:mine", "1")).await;
    let cli = AgentTask {
        mode: AgentMode::Cli,
        session_id: Some("typed".into()),
        ..talk("cli", None)
    };
    put(&f, cli, None).await;
    put(
        &f,
        moved("moved", None, "after"),
        had("synthetic", "before"),
    )
    .await;
    put(&f, talk("over", Some(1)), had("synthetic", "done")).await;
    put(&f, talk("later", None), had("synthetic", "strange")).await;
    // A version to come wrote it: this one cannot read the conversation, but whose it is.
    let sql = "UPDATE agents_chats SET body=json_set(body,'$.process','new') WHERE id='later'; \
        INSERT INTO agents_tasks(id,state,updated_ms,body) VALUES('broken','idle',0,'{')";
    let written = f.svc.db.write(move |tx| tx.execute_batch(sql)).await;
    written.expect("owned write");

    let asked = [
        ("synthetic", "one", Some("talk")),
        // The same name in another tool is another conversation.
        ("codex", "one", None),
        ("registered:mine", "1", Some("mine")),
        ("registered:other", "1", None),
        ("claude", "typed", Some("cli")),
        // Nobody knows what the ID of a registered tool looks like.
        ("registered:mine", "typed", None),
        ("synthetic", "after", Some("moved")),
        ("synthetic", "before", None),
        ("synthetic", "done", None),
        ("synthetic", "strange", Some("later")),
    ];
    for (tool, id, expected) in asked {
        let found = f.svc.db.read(move |tx| holder(tx, tool, id, None)).await;
        let found = found.expect("read").map(|task| task.id);
        assert_eq!(found.as_deref(), expected, "{tool} {id}");
    }
    // Its row is no JSON: whether it has the conversation of a past task is not known, and what
    // speaks for it counts.
    let torn = |id: &str, profile: &str, continues: Option<&str>| AgentTask {
        profile: profile.into(),
        continues: continues.map(str::to_owned),
        ..talk(id, None)
    };
    let past = |id: &str, profile: &str| AgentTask {
        profile: profile.into(),
        ..talk(id, Some(2))
    };
    put(&f, past("first", "a"), had("synthetic", "first")).await;
    let between = AgentTask {
        continues: Some("first".into()),
        ..past("between", "b")
    };
    put(&f, between, had("synthetic", "nobody knows")).await;
    let goes_on = torn("goes on", "c", Some("between"));
    put(&f, goes_on, had("synthetic", "nobody knows")).await;
    put(&f, past("alike", "d"), had("claude", "alike")).await;
    put(&f, past("else", "e"), had("claude", "else")).await;
    let same_tool = torn("same tool", "d", None);
    put(&f, same_tool, had("claude", "nobody knows")).await;
    // In a terminal the task itself says which one it has.
    let typing = AgentTask {
        profile: "e".into(),
        ..moved("typing", None, "typed there")
    };
    put(&f, typing, had("claude", "nobody knows")).await;
    let sql =
        "UPDATE agents_chats SET body='{' WHERE id IN ('between','goes on','same tool','typing')";
    let written = f.svc.db.write(move |tx| tx.execute_batch(sql)).await;
    written.expect("owned write");
    let asked = [
        ("synthetic", "first", None, Some("goes on")),
        ("synthetic", "first", Some("mine"), Some("goes on")),
        ("synthetic", "first", Some("goes on"), None),
        ("claude", "alike", None, Some("same tool")),
        // The tool in common alone does not keep a task from its own conversation.
        ("claude", "alike", Some("mine"), None),
        ("claude", "else", None, None),
        ("synthetic", "done", None, None),
    ];
    for (tool, id, except, expected) in asked {
        let read = f.svc.db.read(move |tx| holder(tx, tool, id, except)).await;
        let found = read.expect("read").map(|task| task.id);
        assert_eq!(found.as_deref(), expected, "{tool} {id} {except:?}");
    }
    let one = async |except: &'static str| {
        let read = f
            .svc
            .db
            .read(move |tx| holder(tx, "synthetic", "one", Some(except)));
        read.await.expect("read")
    };
    let named = TaskRef {
        id: "talk".into(),
        title: "제목 talk".into(),
        closed: false,
    };
    assert_eq!(one("mine").await, Some(named));
    assert_eq!(one("talk").await, None);
}

#[tokio::test]
async fn the_last_to_close_used_it_last() {
    let f = Fixture::new();
    let last = || async {
        let read = f.svc.db.read(|tx| last_user(tx, "synthetic", "one")).await;
        read.expect("read").map(|task| task.id)
    };
    assert_eq!(last().await, None);
    put(&f, talk("open", None), had("synthetic", "one")).await;
    assert_eq!(last().await, None);
    put(&f, moved("b", Some(20), "one"), had("synthetic", "one")).await;
    put(&f, talk("a", Some(10)), had("synthetic", "one")).await;
    put(&f, talk("other", Some(30)), had("codex", "one")).await;
    put(&f, moved("away", Some(40), "two"), had("synthetic", "one")).await;
    assert_eq!(last().await.as_deref(), Some("b"));

    // Whatever its name looks like in the row.
    let named = r#"a "name" \ 이름"#;
    put(&f, talk("named", Some(50)), had("synthetic", named)).await;
    let read = f.svc.db.read(move |tx| last_user(tx, "synthetic", named));
    let found = read.await.expect("read").map(|task| task.id);
    assert_eq!(found.as_deref(), Some("named"));
}

#[tokio::test]
async fn those_before_and_after_are_named() {
    let f = Fixture::new();
    let goes_on = |id: String, from: &str| AgentTask {
        continues: Some(from.into()),
        ..talk(&id, Some(1))
    };
    put(&f, goes_on("a".into(), "deleted"), had("synthetic", "one")).await;
    for number in 0..21 {
        let task = goes_on(format!("b{number}"), "a");
        put(&f, task, had("synthetic", "one")).await;
    }
    let shown = past(&f, "a").await;
    assert_eq!(shown.before, None, "its record was deleted");
    let after: Vec<_> = shown.after.iter().map(|task| task.id.clone()).collect();
    let expected: Vec<_> = (1..21).rev().map(|number| format!("b{number}")).collect();
    assert_eq!(after, expected);

    let shown = past(&f, "b3").await;
    let before = TaskRef {
        id: "a".into(),
        title: "제목 a".into(),
        closed: true,
    };
    assert_eq!(shown.before, Some(before));
    assert!(shown.after.is_empty());
}

#[tokio::test]
async fn a_record_that_the_tool_lost_is_told() {
    let f = Fixture::new();
    let folder = tempfile::tempdir().expect("work folder");
    let work = folder.path().canonicalize().expect("real path");
    let file = work.join("session.jsonl");
    std::fs::write(&file, "").expect("owned file");
    let named = Record {
        id: "s".into(),
        file: file.clone(),
        folder: work.clone(),
    };
    let named = serde_json::to_string(&named).expect("a record");
    let task = |id| AgentTask {
        profile: "pi".into(),
        workdir: work.display().to_string(),
        worktree_path: None,
        ..talk(id, Some(1))
    };
    put(&f, task("a"), had("pi", &named)).await;
    let shown = past(&f, "a").await;
    assert_eq!(shown.carry_on, CarryOn::Ready { alone: false });
    assert_eq!(shown.leaves.record.as_deref(), file.to_str());
    assert_eq!(shown.leaves.folder.as_deref(), work.to_str());

    let gone = |shown: PastTask| (shown.carry_on, shown.leaves.record);
    std::fs::remove_file(&file).expect("owned file");
    let reason = PastReason::RecordGone;
    assert_eq!(gone(past(&f, "a").await), (CarryOn::No { reason }, None));

    // The tool itself did not find it, whatever is on the disk.
    std::fs::write(&file, "").expect("owned file");
    let failed = had("pi", &named).map(|record| ChatRecord {
        failure: Some(ChatFailure::Open {
            why: OpenFailure::Gone,
        }),
        ..record
    });
    put(&f, talk("b", None), failed).await;
    assert_eq!(past(&f, "a").await.carry_on, CarryOn::No { reason });
}

/// Ended also when the test fails.
pub(crate) struct Program(Child);

/// A program of task a, still running without a terminal.
pub(crate) async fn live_program(f: &Fixture) -> Program {
    let mut program = Command::new("sh");
    program
        .args(["-c", "echo 끝났습니다; exec sleep 60"])
        .env("DEVBOX_AGENT_ID", "a")
        .env("DEVBOX_INSTANCE", f.svc.paths.instance.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    let program = Program(program.spawn().expect("a program"));
    // Until then its environment is the one of the test.
    let environ = format!("/proc/{}/environ", program.0.id());
    while !std::fs::read_to_string(&environ).is_ok_and(|read| read.contains("DEVBOX_AGENT_ID=a")) {
        tokio::task::yield_now().await;
    }
    program
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
async fn a_program_left_in_the_terminal_keeps_the_conversation_there() {
    let f = Fixture::new();
    let folder = tempfile::tempdir().expect("work folder");
    let task = AgentTask {
        profile: "synth".into(),
        workdir: folder
            .path()
            .canonicalize()
            .expect("real path")
            .display()
            .to_string(),
        ..moved("a", Some(1), "one")
    };
    put(&f, task.clone(), had("synthetic", "one")).await;
    // Another one had the same conversation before it.
    let earlier = AgentTask {
        workdir: task.workdir.clone(),
        profile: "synth".into(),
        ..talk("b", Some(0))
    };
    put(&f, earlier, had("synthetic", "one")).await;
    assert!(!f.svc.terminal_runs(&task).await);
    let ready = CarryOn::Ready { alone: false };
    assert_eq!(past(&f, "a").await.carry_on, ready);

    let program = live_program(&f).await;
    assert!(f.svc.terminal_runs(&task).await);
    let reason = PastReason::Running;
    for id in ["a", "b"] {
        assert_eq!(past(&f, id).await.carry_on, CarryOn::No { reason }, "{id}");
    }
    // Without its record nothing would say that the program has the conversation.
    let delete = async || {
        let ids = vec!["a".into()];
        let answer = f
            .svc
            .delete_history(DeleteHistory {
                ids,
                confirmed_cleanup: vec![],
            })
            .await;
        answer.expect("an answer")
    };
    let kept = KeptHistory {
        id: "a".into(),
        reason: KeptReason::Ending,
    };
    assert_eq!(delete().await.kept, [kept]);
    drop(program);
    assert!(!f.svc.terminal_runs(&task).await);
    assert_eq!(delete().await.deleted, ["a"]);
}

#[tokio::test]
async fn a_replaced_directory_is_not_offered_to_a_receiver() {
    let f = Fixture::new();
    let path = f.svc.paths.home.join("link");
    std::os::unix::fs::symlink(&f.svc.paths.home, &path).expect("link");
    let task = AgentTask {
        workdir: path.display().to_string(),
        ..talk("a", Some(1))
    };
    put(&f, task, had("synthetic", "one")).await;
    assert!(past(&f, "a").await.leaves.folder.is_none());
}
