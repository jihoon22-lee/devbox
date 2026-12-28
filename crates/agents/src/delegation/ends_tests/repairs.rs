//! Repeated transfers, project worktrees and the surviving views of a deletion.
use super::*;
use crate::{
    AgentsChangedTopic, AgentsTimelineChangedTopic, DeleteHistory, GetKeep, SetKeep,
    TimelineChanged,
    delegation::{
        PairPlace,
        pairs_tests::{project, write},
    },
    service::now_ms,
};
use devbox_core::{HubMessage, HubReceiver};
use devbox_protocol::Topic;
use futures::FutureExt;
use std::sync::Arc;

#[tokio::test]
async fn an_older_terminal_entry_finds_the_current_seat() {
    let f = family(&["a", "b", "c"], 3).await;
    moved(&f, "a").await;
    close(&f, "a", CloseHow::Ended).await;
    let second = continued(&f, request("a")).await;
    moved(&f, &second.id).await;
    close(&f, &second.id, CloseHow::Ended).await;
    f.write("c", |_, _, task| {
        task.state = AgentState::Running;
        Ok(())
    })
    .await;
    let p = request("a");
    let full = f.svc.start(p.clone()).await;
    assert!(
        matches!(full, Err(Fail::Domain(AgentsError::SeatsFull { .. }))),
        "older entry bypassed the limit"
    );
    close(&f, "c", CloseHow::Ended).await;
    let new = continued(&f, p.clone()).await;
    assert_eq!(new.delegated_by.as_deref(), Some("parent"));
    let again = f.again();
    again.restore_chats().await.expect("restore");
    assert_eq!(again.start(p).await.expect("repeat").id, new.id);
    assert_eq!(count(&f, "SELECT COUNT(*) FROM agents_tasks").await, 6);
    let id = new.id;
    let number = f
        .svc
        .db
        .read(move |tx| {
            tx.query_row(
                "SELECT number FROM agents_children WHERE task=?1 AND parent='parent'",
                [id],
                |r| r.get::<_, u32>(0),
            )
        })
        .await
        .expect("one bound seat");
    assert_eq!(number, 1);
    assert_eq!(used(&f).await, 3);
}

#[tokio::test]
async fn a_missing_holder_cannot_leave_a_child_unbound() {
    let f = family(&["a"], 1).await;
    moved(&f, "a").await;
    close(&f, "a", CloseHow::Ended).await;
    f.svc
        .db
        .write(|tx| tx.execute("UPDATE agents_children SET task=NULL", []))
        .await
        .expect("missing holder");
    let result = f.svc.start(request("a")).await;
    assert!(matches!(
        result,
        Err(Fail::Domain(AgentsError::PastUnavailable { .. }))
    ));
    assert_eq!(count(&f, "SELECT COUNT(*) FROM agents_tasks").await, 2);
}

#[tokio::test]
async fn a_returned_project_child_checks_the_worktree_against_the_project() {
    for (changed, replaced) in [(false, false), (true, false), (false, true)] {
        let mut f = Fixture::new();
        let home = f.svc.paths.home.clone();
        let marker = home.join("host.started");
        let host = home.join("host");
        devbox_test_support::write_executable(
            &host,
            &format!(
                "#!/bin/sh\n: > {}\nexit 1\n",
                crate::plan::sh_quote(&marker.to_string_lossy())
            ),
        );
        Arc::get_mut(&mut f.svc).expect("owned").devbox_bin = host.display().to_string();
        f.svc.chats.connect(&f.svc);
        let root = home.join("project");
        let file = ".synthetic/config.json";
        write(&root, file, "{}");
        let place = project(&f.svc, &root).await.place;
        let PairPlace::Project { ref project_id, .. } = place else {
            panic!("project")
        };
        let project_id = project_id.clone();
        let mut pair = choice(&root, "synth", "narrow");
        pair.place = place;
        let confirmed = confirm(&f.svc, pair, TrustChoice::Use).await;
        let work = folder(&f);
        let output = std::process::Command::new("git")
            .current_dir(&root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["worktree", "add", "-b", "agent/child"])
            .arg(&work)
            .arg("base")
            .output()
            .expect("worktree");
        assert!(output.status.success());
        conversation(&f, "parent", None, AgentState::Idle).await;
        conversation(&f, "a", Some("parent"), AgentState::Idle).await;
        let body = serde_json::to_string(&Body {
            checkout: Some((
                work.display().to_string(),
                crate::chat::trust::FolderId::of(&work)
                    .expect("checkout")
                    .to_string(),
            )),
            call: "one".into(),
            turn: "turn".into(),
            generation: 1,
            pair: "t1".into(),
            confirmed,
        })
        .expect("seat");
        f.write("a", move |tx, chat, task| {
            task.location = TaskLocation::Worktree;
            task.worktree_path = Some(task.workdir.clone());
            task.project_id = Some(project_id);
            task.branch = Some("agent/child".into());
            task.base_branch = Some("base".into());
            chat.record.folder = task.workdir.clone();
            tx.execute_batch(
                r#"INSERT INTO agents_lines VALUES ('line',1);
                INSERT INTO agents_delegation VALUES
                    ('parent','line',1,1,'{"next":2,"pairs":[],"refused":null}');"#,
            )?;
            tx.execute(
                "INSERT INTO agents_children(parent,number,line,state,task,request,body)
                 VALUES ('parent',1,'line','bound','a','first',?1)",
                [body],
            )?;
            Ok(())
        })
        .await;
        moved(&f, "a").await;
        close(&f, "a", CloseHow::Ended).await;
        if changed {
            write(&work, file, "changed");
        }
        if replaced {
            fs::rename(&work, home.join("moved")).expect("move the original");
            write(&work, file, "{}");
        }
        let new = continued(&f, request("a")).await;
        assert_eq!(new.location, TaskLocation::Directory);
        assert_eq!(new.worktree_path, None);
        assert_eq!(new.workdir, work.display().to_string());
        assert_eq!(new.delegated_by.as_deref(), Some("parent"));
        assert_eq!(
            marker.exists(),
            !changed && !replaced,
            "must reach the fake host exactly when unchanged"
        );
        if changed {
            let failure = f.row(&new.id).await.record.failure;
            assert!(matches!(failure,Some(crate::ChatFailure::Start{text}) if text.contains(file)));
        }
        if replaced {
            assert!(matches!(f.row(&new.id).await.record.failure,
                Some(crate::ChatFailure::Start { text }) if text.contains("폴더")));
        }
    }
}

fn events(receiver: &mut HubReceiver) -> Vec<(String, u64)> {
    let mut found = vec![];
    while let Some(Some(HubMessage::Event { rev, payload })) = receiver.recv().now_or_never() {
        found.push((payload.to_string(), rev));
    }
    found
}

#[tokio::test]
async fn deleting_history_refreshes_each_surviving_conversation_once() {
    for automatic in [false, true] {
        for (remove, survivor) in [("a", "parent"), ("parent", "a"), ("other", "parent")] {
            let f = family(&["a"], 1).await;
            conversation(&f, "other", None, AgentState::Idle).await;
            f.write("parent", move |tx, _, _| {
                tx.execute(
                    r#"UPDATE agents_delegation SET body=json_set(body,'$.refused',
                    json_object('name','target','atMs',4,'why',json_object('kind','shared','task',
                        json_object('id',?1,'title','old','closed',json('false')))))"#,
                    [remove],
                )?;
                Ok(())
            })
            .await;
            let mut changes = f.svc.hub.subscribe(AgentsChangedTopic::NAME);
            let mut timelines = f.svc.hub.subscribe(AgentsTimelineChangedTopic::NAME);
            assert!(
                f.svc
                    .delete_one(remove, false)
                    .await
                    .expect("refused")
                    .is_err()
            );
            assert!(events(&mut changes).is_empty() && events(&mut timelines).is_empty());
            close(&f, remove, CloseHow::Ended).await;
            let now = now_ms();
            f.svc
                .db
                .write(move |tx| {
                    let mut task = store::get(tx, remove)?.expect("closed");
                    task.closed_ms = Some(now - 100 * 86_400_000);
                    store::put(tx, &task)
                })
                .await
                .expect("age");
            let before = f.row(survivor).await.record.head;
            events(&mut changes);
            events(&mut timelines);
            if automatic {
                let days = Some(90);
                let preview = f.svc.history_keep(GetKeep { days }).await.expect("preview");
                f.svc
                    .set_history_keep(SetKeep {
                        days,
                        expect: preview.days,
                        count: Some(preview.count),
                    })
                    .await
                    .expect("retention");
                f.svc.hourly(now).await.expect("daily");
            } else {
                let deleted = f
                    .svc
                    .delete_history(DeleteHistory {
                        ids: vec![remove.into()],
                        confirmed_cleanup: vec![],
                    })
                    .await
                    .expect("delete");
                assert_eq!(deleted.deleted, [remove]);
            }
            assert!(f.svc.get(remove).await.is_err());
            let changed = events(&mut changes);
            assert_eq!(changed.len(), 1, "{remove} automatic={automatic}");
            let event: crate::AgentsChanged = serde_json::from_str(&changed[0].0).expect("changed");
            assert_eq!(event.id, survivor);
            let timeline = events(&mut timelines);
            assert_eq!(timeline.len(), 1);
            assert_eq!(timeline[0].1, changed[0].1);
            let event: TimelineChanged = serde_json::from_str(&timeline[0].0).expect("timeline");
            assert_eq!(event.id, survivor);
            assert_eq!(event.head, before + 1);
            assert_eq!(f.row(survivor).await.record.head, event.head);
            if survivor == "parent" {
                assert!(
                    f.svc
                        .delegation(GetAgent {
                            id: survivor.into()
                        })
                        .await
                        .expect("settings")
                        .refused
                        .is_none()
                );
            } else {
                assert_eq!(f.svc.get(survivor).await.expect("child").delegated_by, None);
            }
            f.svc
                .delete_one(remove, false)
                .await
                .expect("repeat")
                .expect("deleted");
            assert!(events(&mut changes).is_empty() && events(&mut timelines).is_empty());
        }
    }
}

pub(super) async fn still_spent(f: &Fixture, id: &str, enable: bool) {
    refuses_start(f, id, enable, 3, No::Used).await;
}

pub(super) async fn refuses_start(f: &Fixture, id: &str, enable: bool, used: u32, expected: No) {
    let generation = f.row(id).await.generation;
    let wrote = f
        .svc
        .chat_write(id, generation, |_, chat, _| {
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
    if enable {
        let target = choice(&folder(f), "claude", "default");
        let saved = f
            .svc
            .set_delegation(SetDelegation {
                id: id.to_owned(),
                generation,
                version: 1,
                enabled: true,
                pairs: vec![target],
                trust: None,
                stop_running: false,
                confirmed: None,
            })
            .await
            .expect("enable");
        assert_eq!(saved.used, used);
    }
    let wrote = f
        .svc
        .chat_write(id, generation, |tx, chat, _| {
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
        parent: id.to_owned(),
        generation,
        turn: "turn".into(),
        call: "one".into(),
    };
    assert_eq!(
        f.svc
            .start_child(&caller, "t1", "test")
            .await
            .expect("refused")
            .err(),
        Some(expected)
    );
}

pub(super) async fn rest_child(f: &Fixture) {
    f.write("b", |_, _, task| {
        task.state = AgentState::Idle;
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn deleting_the_first_granted_continuation_keeps_the_budget() {
    let f = family(&["a", "b", "c"], 3).await;
    let mut earlier = talk("old", Some(1));
    earlier.profile = "synth".into();
    earlier.location = TaskLocation::Directory;
    earlier.workdir = folder(&f).display().to_string();
    earlier.project_id = None;
    put(&f, earlier, had("synthetic", "talk-parent")).await;
    f.write("parent", |_, _, task| {
        task.continues = Some("old".into());
        Ok(())
    })
    .await;
    for id in ["a", "b", "c", "parent"] {
        close(&f, id, CloseHow::Ended).await;
    }
    f.svc
        .delete_one("parent", false)
        .await
        .expect("delete")
        .expect("closed");
    let kept = f
        .svc
        .delegation(GetAgent { id: "old".into() })
        .await
        .expect("counter");
    assert_eq!((kept.used, kept.enabled, kept.pairs.len()), (3, false, 0));
    let next = continued(&f, request("old")).await;
    let saved = f
        .svc
        .delegation(GetAgent {
            id: next.id.clone(),
        })
        .await
        .expect("line");
    assert_eq!(
        (saved.used, saved.enabled, saved.pairs.len()),
        (3, false, 0)
    );
    still_spent(&f, &next.id, true).await;
}

#[tokio::test]
async fn selecting_an_entry_before_activation_still_uses_the_same_line() {
    let f = family(&[], 3).await;
    let mut earlier = talk("old", Some(1));
    earlier.profile = "synth".into();
    earlier.location = TaskLocation::Directory;
    earlier.workdir = folder(&f).display().to_string();
    earlier.project_id = None;
    put(&f, earlier, had("synthetic", "talk-parent")).await;
    f.write("parent", |_, _, task| {
        task.continues = Some("old".into());
        Ok(())
    })
    .await;
    close(&f, "parent", CloseHow::Ended).await;
    let next = continued(&f, request("old")).await;
    let saved = f
        .svc
        .delegation(GetAgent { id: next.id })
        .await
        .expect("line");
    assert_eq!((saved.used, saved.enabled), (3, false));
}
