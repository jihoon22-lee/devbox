//! Exercise the writes that close, move, continue and delete a conversation.
use super::{
    pairs_tests::{choice, confirm},
    seats::{self, Body, Caller, No},
    store::{Stored, delegation},
};
use crate::{
    AgentMode, AgentTask, AgentUsage, AgentsError, ChatProcess, GetAgent, OpenTurn, SetDelegation,
    StartAgentTask, StartTarget, TaskLocation, ToTerminal, TrustChoice,
    chat::{ChatWrite, test_fixture::Fixture},
    past_tests::{had, put, talk},
    state::{AgentState, CloseHow},
    store,
};
use devbox_harness::{
    adapter::TurnBy,
    model::{ChosenSettings, ReportedPermission},
};
use devbox_protocol::Fail;
use rusqlite::params;
use std::{fs, path::PathBuf, time::Duration};

fn folder(f: &Fixture) -> PathBuf {
    f.svc.paths.home.join("work")
}

async fn conversation(f: &Fixture, id: &str, parent: Option<&str>, state: AgentState) {
    let task = AgentTask {
        profile: "synth".into(),
        location: TaskLocation::Directory,
        project_id: None,
        worktree_path: None,
        workdir: folder(f).display().to_string(),
        branch: None,
        base_branch: None,
        delegated_by: parent.map(String::from),
        state,
        ..talk(id, None)
    };
    put(f, task, had("synthetic", &format!("talk-{id}"))).await;
}

async fn family(children: &[&str], used: u32) -> Fixture {
    let f = Fixture::new();
    fs::create_dir(folder(&f)).expect("work");
    f.svc.chats.connect(&f.svc);
    conversation(&f, "parent", None, AgentState::Idle).await;
    for id in children {
        conversation(
            &f,
            id,
            Some("parent"),
            if *id == "b" {
                AgentState::Running
            } else {
                AgentState::Idle
            },
        )
        .await;
    }
    let target = confirm(
        &f.svc,
        choice(&folder(&f), "claude", "default"),
        TrustChoice::Use,
    )
    .await;
    let body = serde_json::to_string(&Body {
        call: "one".into(),
        turn: "turn".into(),
        generation: 1,
        pair: "t1".into(),
        confirmed: target.clone(),
    })
    .expect("bound");
    let settings = serde_json::to_string(&Stored {
        pairs: vec![target],
        next: 2,
        refused: None,
    })
    .expect("settings");
    let ids = children.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    f.write("parent", move |tx, _, _| {
        tx.execute("INSERT INTO agents_lines VALUES ('line',?1)", [used])?;
        tx.execute(
            "INSERT INTO agents_delegation VALUES ('parent','line',1,1,?1)",
            [settings],
        )?;
        for (i, id) in ids.iter().enumerate() {
            tx.execute(
                "INSERT INTO agents_children(parent,number,line,state,task,request,halt_ms,body)
                 VALUES ('parent',?1,'line','bound',?2,?3,3,?4)",
                params![i + 1, id, format!("request-{i}"), body],
            )?;
        }
        Ok(())
    })
    .await;
    f
}

async fn close(f: &Fixture, id: &str, how: CloseHow) {
    f.svc
        .close_task(
            id,
            how,
            AgentUsage {
                tokens: None,
                truncated: false,
            },
            |_, _| Ok(()),
        )
        .await
        .expect("close");
}

async fn moved(f: &Fixture, id: &str) {
    let p = ToTerminal {
        id: id.into(),
        generation: 1,
        stop_running: false,
        confirmed: None,
    };
    let task = f.svc.leave_chat(&p).await.expect("move").task;
    assert_eq!(task.mode, AgentMode::Cli);
    assert!(task.was_chat);
}

fn request(before: &str) -> StartAgentTask {
    StartAgentTask {
        request_id: crate::create::new_id(),
        target: StartTarget::Past {
            task: before.into(),
            alone: true,
        },
        mode: AgentMode::Chat,
        title: None,
        profile: "synth".into(),
        prompt: String::new(),
        trust: None,
        settings: Some(ChosenSettings {
            permission: Some("narrow".into()),
            ..Default::default()
        }),
        delegation: None,
    }
}

async fn continued(f: &Fixture, p: StartAgentTask) -> AgentTask {
    let task = f.svc.start(p).await.expect("continued");
    // Let the fixture's absent host reach the ordinary start failure.
    tokio::time::timeout(Duration::from_secs(20), async {
        while f.row(&task.id).await.record.process != ChatProcess::Off {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("host ended");
    f.svc.get(&task.id).await.expect("task")
}

async fn count(f: &Fixture, sql: &'static str) -> u32 {
    f.svc
        .db
        .read(move |tx| tx.query_row(sql, [], |r| r.get(0)))
        .await
        .expect("count")
}

async fn used(f: &Fixture) -> u32 {
    count(f, "SELECT used FROM agents_lines WHERE line='line'").await
}

async fn running(f: &Fixture) -> usize {
    f.svc
        .db
        .read(|tx| seats::running(tx, "line", None))
        .await
        .expect("running")
        .len()
}

async fn held(f: &Fixture) {
    f.write("parent", |tx, _, _| {
        tx.execute(
            "INSERT INTO agents_children(parent,number,line,state,request,body)
            VALUES ('parent',3,'line','held','held','{}')",
            [],
        )?;
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_moved_parent_starts_nothing() {
    let f = family(&["b"], 2).await;
    held(&f).await;
    moved(&f, "parent").await;
    assert_eq!(used(&f).await, 1);
    assert_eq!(running(&f).await, 1);
    assert_eq!(count(&f, "SELECT enabled FROM agents_delegation").await, 0);
    let caller = Caller {
        parent: "parent".into(),
        generation: 1,
        turn: "turn".into(),
        call: "one".into(),
    };
    assert!(matches!(
        f.svc
            .start_child(&caller, "t1", "test")
            .await
            .expect("refused"),
        Err(No::Off)
    ));
}

#[tokio::test]
async fn closing_never_stops_a_child_or_returns_its_start() {
    for how in [CloseHow::Ended, CloseHow::Merged, CloseHow::Discarded] {
        let f = family(&["b"], 2).await;
        held(&f).await;
        close(&f, "parent", how).await;
        assert_eq!(used(&f).await, 1);
        assert_eq!(running(&f).await, 1);
        assert_eq!(count(&f, "SELECT enabled FROM agents_delegation").await, 0);
        assert_eq!(
            f.svc.get("b").await.expect("child").state,
            AgentState::Running
        );
    }
}

#[tokio::test]
async fn a_continued_parent_has_no_more_starts() {
    let f = family(&["a", "b", "c"], 3).await;
    close(&f, "parent", CloseHow::Ended).await;
    let current = continued(&f, request("parent")).await;
    let id = current.id.clone();
    let saved = f
        .svc
        .delegation(GetAgent { id: id.clone() })
        .await
        .expect("settings");
    assert_eq!(
        (saved.version, saved.used, saved.enabled, saved.pairs.len()),
        (1, 3, false, 0)
    );
    assert_eq!(running(&f).await, 1);
    assert_eq!(
        f.svc.get("b").await.expect("child").delegated_by.as_deref(),
        Some("parent")
    );
    let generation = f.row(&id).await.generation;
    let wrote = f
        .svc
        .chat_write(&id, generation, |_, chat, _| {
            chat.record.version = Some("1.0.0".into());
            chat.record.reported.permission = Some(ReportedPermission {
                value: Some("narrow".into()),
                ..Default::default()
            });
            Ok(())
        })
        .await
        .expect("permission");
    assert!(matches!(wrote, ChatWrite::Done(())));
    let target = choice(&folder(&f), "claude", "default");
    let saved = f
        .svc
        .set_delegation(SetDelegation {
            id: id.clone(),
            generation,
            version: 1,
            enabled: true,
            pairs: vec![target.clone()],
            trust: None,
            stop_running: false,
            confirmed: None,
        })
        .await
        .expect("enable");
    assert_eq!(saved.used, 3);
    let wrote = f
        .svc
        .chat_write(&id, generation, |tx, chat, _| {
            chat.record.turn = Some(OpenTurn {
                id: "turn".into(),
                by: TurnBy::User,
                started_ms: 1,
                quiet: false,
            });
            tx.execute(
                "INSERT INTO agents_calls VALUES (?1,?2,'one','turn','hash','asked','{}')",
                params![chat.id, chat.generation],
            )
            .expect("call");
            Ok(())
        })
        .await
        .expect("turn");
    assert!(matches!(wrote, ChatWrite::Done(())));
    let caller = Caller {
        parent: id.clone(),
        generation,
        turn: "turn".into(),
        call: "one".into(),
    };
    assert!(matches!(
        f.svc
            .start_child(&caller, "t1", "test")
            .await
            .expect("refused"),
        Err(No::Used)
    ));
    close(&f, &id, CloseHow::Ended).await;
    devbox_test_support::write_executable(
        &f.svc.paths.home.join("fixture-bin/synthetic"),
        "#!/bin/sh\necho '{\"probed\":{\"type\":\"ready\",\"version\":\"1.0.0\",\"support\":[]}}'\n",
    );
    let mut again = request(&id);
    again.delegation = Some(vec![target]);
    let next = continued(&f, again).await;
    f.svc
        .delete_one("parent")
        .await
        .expect("delete")
        .expect("closed");
    let settings = f
        .svc
        .delegation(GetAgent { id: next.id })
        .await
        .expect("settings");
    assert_eq!(
        (
            settings.version,
            settings.enabled,
            settings.pairs.len(),
            settings.used
        ),
        (1, true, 1, 3)
    );
    assert_eq!(count(&f, "SELECT count(*) FROM agents_lines").await, 1);
    assert_eq!(f.svc.get("b").await.expect("ordinary").delegated_by, None);
}

#[tokio::test]
async fn a_parents_worktree_waits_for_its_child() {
    let f = family(&["b"], 1).await;
    f.write("parent", |_, _, task| {
        task.location = TaskLocation::Worktree;
        task.worktree_path = Some(task.workdir.clone());
        Ok(())
    })
    .await;
    close(&f, "parent", CloseHow::Discarded).await;
    let parent = f.svc.get("parent").await.expect("discarded");
    assert!(matches!(
        f.svc.require_unused_folder(&parent, &folder(&f)).await,
        Err(Fail::Domain(AgentsError::FolderInUse { .. }))
    ));
    close(&f, "b", CloseHow::Ended).await;
    f.svc
        .require_unused_folder(&parent, &folder(&f))
        .await
        .expect("cleanup allowed");
}

async fn ordinary(f: &Fixture, task: &AgentTask) {
    assert_eq!(task.delegated_by, None);
    let id = task.id.clone();
    f.svc
        .db
        .read(move |tx| {
            assert!(delegation(tx, &id)?.is_none());
            assert!(
                !tx.prepare("SELECT 1 FROM agents_children WHERE task=?1 OR parent=?1")?
                    .exists([id])?
            );
            Ok(())
        })
        .await
        .expect("no delegation");
}

#[tokio::test]
async fn only_a_conversation_itself_has_it() {
    let f = family(&["a"], 1).await;
    let again = f.again();
    assert!(
        again
            .delegation(GetAgent {
                id: "parent".into()
            })
            .await
            .expect("restart")
            .enabled
    );
    close(&f, "a", CloseHow::Ended).await;
    let new = continued(&f, request("a")).await;
    ordinary(&f, &new).await;
    let mut handed = request("parent");
    handed.target = StartTarget::Directory {
        path: folder(&f).display().to_string(),
        project_id: None,
    };
    handed.prompt = "carry this context".into();
    let new = continued(&f, handed).await;
    ordinary(&f, &new).await;
    let mut imported = talk("imported", Some(1));
    imported.imported = true;
    imported.profile = "synth".into();
    imported.location = TaskLocation::Directory;
    imported.workdir = folder(&f).display().to_string();
    imported.project_id = None;
    put(&f, imported, had("synthetic", "external")).await;
    let new = continued(&f, request("imported")).await;
    ordinary(&f, &new).await;
    assert_eq!(used(&f).await, 1);
}

async fn third(f: &Fixture) {
    f.write("parent", |tx, chat, _| {
        chat.record.version = Some("1.0.0".into());
        chat.record.turn = Some(OpenTurn {
            id: "turn".into(),
            by: TurnBy::User,
            started_ms: 1,
            quiet: false,
        });
        chat.record.chosen.permission = Some("narrow".into());
        chat.record.reported.permission = Some(ReportedPermission {
            value: Some("narrow".into()),
            ..Default::default()
        });
        tx.execute(
            "INSERT INTO agents_calls VALUES ('parent',1,'third','turn','hash','asked','{}')",
            [],
        )?;
        Ok(())
    })
    .await;
    let from = Caller {
        parent: "parent".into(),
        generation: 1,
        turn: "turn".into(),
        call: "third".into(),
    };
    conversation(f, "c", None, AgentState::Running).await;
    f.write("parent", move |tx, chat, _| {
        let seat = seats::hold(tx, chat, &from, "t1")?.expect("third start");
        let (_, target) = seats::target(tx, "parent", "t1")?.expect("target");
        let mut child = store::get(tx, "c")?.expect("third child");
        seats::bind(tx, &seat, &target.seen, &mut child)?.expect("bound");
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_child_in_the_terminal_is_the_users() {
    for same in [true, false] {
        let f = family(&["a", "b"], 2).await;
        moved(&f, "a").await;
        f.svc
            .db
            .write(move |tx| {
                let mut task = store::get(tx, "a")?.expect("moved");
                task.state = AgentState::Running;
                if !same {
                    task.session_id = Some("other".into());
                }
                store::put(tx, &task)
            })
            .await
            .expect("terminal");
        assert_eq!(
            count(
                &f,
                "SELECT count(*) FROM agents_children WHERE task='a' AND halt_ms IS NULL"
            )
            .await,
            1
        );
        assert_eq!((running(&f).await, used(&f).await), (1, 2));
        third(&f).await;
        assert_eq!((running(&f).await, used(&f).await), (2, 3));
        close(&f, "a", CloseHow::Ended).await;
        let p = request("a");
        if same {
            let error = f.svc.start(p.clone()).await.expect_err("no seat");
            assert!(
                matches!(error, Fail::Domain(AgentsError::SeatsFull { .. })),
                "{error:?}"
            );
            assert_eq!(count(&f, "SELECT COUNT(*) FROM agents_tasks").await, 4);
            close(&f, "b", CloseHow::Ended).await;
        }
        let new = continued(&f, p).await;
        if same {
            assert_eq!(new.delegated_by.as_deref(), Some("parent"));
            let bound = f
                .svc
                .db
                .read(|tx| {
                    tx.query_row("SELECT task FROM agents_children WHERE number=1", [], |r| {
                        r.get::<_, String>(0)
                    })
                })
                .await
                .expect("seat");
            assert_eq!(bound, new.id);
        } else {
            ordinary(&f, &new).await;
        }
        assert_eq!(used(&f).await, 3);
        assert_eq!(
            f.svc
                .get("a")
                .await
                .expect("before")
                .delegated_by
                .as_deref(),
            Some("parent")
        );
    }
}

#[tokio::test]
async fn deleting_a_child_leaves_its_number_and_cost() {
    let f = family(&["a", "b", "c"], 3).await;
    let news = "INSERT INTO agents_news(parent,number,what,mark,at_ms)
              VALUES ('parent',1,'done','mark',1)";
    f.write("parent", move |tx, _, _| tx.execute(news, []))
        .await;
    close(&f, "a", CloseHow::Ended).await;
    f.svc
        .delete_one("a")
        .await
        .expect("delete")
        .expect("closed");
    assert_eq!(used(&f).await, 3);
    let empty = "SELECT count(*) FROM agents_children
                 WHERE number=1 AND task IS NULL AND body='{}' AND halt_ms IS NULL";
    assert_eq!(count(&f, empty).await, 1);
    assert_eq!(count(&f, "SELECT count(*) FROM agents_news").await, 0);
    close(&f, "parent", CloseHow::Ended).await;
    f.svc
        .delete_one("parent")
        .await
        .expect("delete")
        .expect("parent");
    assert_eq!(count(&f, "SELECT count(*) FROM agents_lines").await, 0);
    ordinary(&f, &f.svc.get("b").await.expect("ordinary child")).await;
}

#[tokio::test]
async fn a_returning_child_also_needs_its_folder() {
    let f = family(&["a", "b"], 2).await;
    let target = confirm(
        &f.svc,
        choice(&folder(&f), "claude", "acceptEdits"),
        TrustChoice::Use,
    )
    .await;
    f.write("parent", move |tx, _, _| {
        let mut child = seats::bound(tx, "a")?;
        child.confirmed = target.clone();
        let settings = Stored {
            pairs: vec![target],
            next: 2,
            refused: None,
        };
        tx.execute(
            "UPDATE agents_children SET body=?1 WHERE task='a'",
            [serde_json::to_string(&child).expect("seat")],
        )?;
        tx.execute(
            "UPDATE agents_delegation SET body=?1",
            [serde_json::to_string(&settings).expect("settings")],
        )?;
        Ok(())
    })
    .await;
    moved(&f, "a").await;
    close(&f, "a", CloseHow::Ended).await;
    let error = f.svc.start(request("a")).await.expect_err("folder busy");
    assert!(matches!(error, Fail::Domain(AgentsError::FolderShared { task }) if task.id == "b"));
    assert_eq!(count(&f, "SELECT COUNT(*) FROM agents_tasks").await, 3);
    assert_eq!(
        count(&f, "SELECT COUNT(*) FROM agents_children WHERE task='a'").await,
        1
    );
}
