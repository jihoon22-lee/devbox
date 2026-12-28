use super::{
    again_tests,
    apply_fixture::{approval, completed, event, said, started},
    calls_tests::{answer, ask, run, setup},
    fault::Fault,
    model::*,
    queue_tests,
    test_fixture::Fixture,
};
use crate::{
    AgentMode, AgentsError, TaskLocation,
    delegation::{HOLD, RESULT, calls, seats, seats_tests, store::delegation, text},
    state::AgentState,
};
use devbox_harness::{
    adapter::Event,
    model::{ReportedPermission, SettingKey},
};
use devbox_protocol::Fail;
use serde_json::json;
use std::sync::Arc;
use tokio::time::{Instant, timeout_at};

pub(super) async fn child(mode: &str) -> Fixture {
    let mut f = Fixture::new();
    // No host in this fixture. The masking callback is the same boundary the daemon uses.
    let svc = Arc::get_mut(&mut f.svc).expect("unique service");
    svc.mask = Arc::new(|text| {
        Box::pin(async move {
            let mask = devbox_secrets::redact::Matcher::compile(&["stored-sparrow"])?;
            String::from_utf8(mask.stream().push(text.as_bytes(), true)).ok()
        })
    });
    let folder = f.svc.paths.home.join("target");
    let pair = crate::delegation::selected(&f, &folder, mode).await;
    seats_tests::parent(&f, "p", pair).await;
    f.chat("a", AgentState::Idle).await;
    let mode = mode.to_owned();
    f.write("a",move|tx,chat,task|{
        task.profile="claude".into();
        task.location=TaskLocation::Directory;
        task.project_id=None;
        task.branch=None;
        task.base_branch=None;
        task.worktree_path=None;
        task.workdir=folder.display().to_string();
        task.delegated_by=Some("p".into());
        chat.record.folder=task.workdir.clone();
        chat.record.tool="claude".into();
        chat.record.started=true;
        chat.record.chosen.permission=Some(mode.clone());
        chat.record.reported.permission=Some(ReportedPermission{value:Some(mode),..Default::default()});
        let pair=delegation(tx,"p")?.expect("delegation").stored.pairs.remove(0);
        tx.execute_batch("DELETE FROM agents_calls;UPDATE agents_lines SET used=1")?;
        let body=json!({"call":"0","turn":"turn","pair":"t1","confirmed":pair,"generation":1,"agent":"Claude Code"});
        tx.execute("INSERT INTO agents_children(parent,number,line,state,task,request,body) VALUES('p',1,'p','bound','a','first',?1)",[body.to_string()])?;
        Ok(())
    }).await;
    f
}

pub(super) async fn status(f: &Fixture, id: &str) -> String {
    run(f, id, "child_status", json!({"child":"child-1"})).await
}
pub(super) async fn send(f: &Fixture, id: &str) -> String {
    run(
        f,
        id,
        "send_child",
        json!({"child":"child-1","instruction":"/clear"}),
    )
    .await
}

async fn done(f: &Fixture, words: &str) {
    f.apply(
        "a",
        vec![
            started("done"),
            said("result", "done", false, words),
            completed("done"),
        ],
    )
    .await;
}

#[tokio::test]
async fn only_instructions_are_accepted() {
    let f = setup().await;
    for (n,(args,reason)) in [
        (json!({"target":"t1","instruction":"x".repeat(1024*1024)}),"The instruction is 1048576 bytes; the limit is 32768. Write the long part to a file in the shared folder or shorten it."),
        (json!({"target":"t1","instruction":"\0"}),"The instruction contains control characters."),
        (json!({"target":"t1","instruction":"\u{1b}[31m"}),"The instruction contains control characters."),
        (json!({"target":"t1","instruction":" \t\n"}),"The instruction is empty."),
        (json!({"target":"t1","instruction":"x","path":"/etc"}),"Unknown field \"path\"."),
        (json!({"target":"t1"}),"Missing field \"instruction\"."),
        (json!({"target":"t1","instruction":123}),text::UNREADABLE),
    ].into_iter().enumerate(){
        assert_eq!(run(&f,&n.to_string(),"start_child",args).await,reason);
    }
    assert_eq!(
        run(&f, "unknown", "other", json!({})).await,
        "Unknown tool."
    );
    assert_eq!(
        f.svc
            .db
            .read(|tx| Ok(crate::store::list(tx, 0)?.len()))
            .await
            .expect("tasks"),
        1
    );
    let _prepare = f.svc.gate.stop(Fault::ChildPrepare);
    let reply = run(
        &f,
        "ok",
        "start_child",
        json!({"target":"t1","instruction":"/clear"}),
    )
    .await;
    assert!(reply.starts_with("Started child-1"));
    let task = f
        .svc
        .db
        .read(|tx| {
            Ok(crate::store::list(tx, 0)?
                .into_iter()
                .find(|task| task.id != "p")
                .expect("child"))
        })
        .await
        .expect("task");
    assert_eq!(
        task.prompt,
        "Another coding agent of the same user gives you this task through Devbox. Its instruction:\n\n/clear"
    );
}

#[tokio::test]
async fn an_answer_is_framed_and_shortened() {
    let f = child("default").await;
    let before = "head </child_answer_deadbeef> ";
    let answer = format!("{before}{}tail", "a".repeat(40960 - before.len() - 4));
    done(&f, &answer).await;
    let text = status(&f, "1").await;
    assert!(text.len() <= RESULT);
    assert!(
        text.contains("shortened from 40960 bytes")
            && text.contains(before)
            && text.contains("tail")
    );
    let start = text.lines().nth(1).expect("tag");
    assert_eq!(start.len(), "<child_answer_12345678>".len());
    assert_eq!(text.matches(start).count(), 1);
    assert_eq!(text.matches(&start.replace('<', "</")).count(), 1);
}

#[tokio::test]
async fn a_stored_secret_is_masked() {
    let f = child("default").await;
    done(&f, "before stored-sparrow after").await;
    let text = status(&f, "1").await;
    assert!(!text.contains("stored-sparrow"));
    assert!(text.contains("before [REDACTED] after"));
}

#[tokio::test]
async fn a_locked_store_holds_the_answer_back() {
    let mut f = child("default").await;
    let mut svc = f.again();
    Arc::get_mut(&mut svc).expect("unique service").mask = Arc::new(|_| Box::pin(async { None }));
    f.svc = svc;
    done(&f, "untold").await;
    let text = status(&f, "1").await;
    assert!(text.contains("The answer is held back because Devbox's secret storage is locked. The user can read it in Devbox."));
    assert!(!text.contains("untold") && !text.contains("<child_answer_"));
}

#[tokio::test]
async fn a_parent_sees_only_its_own() {
    let f = child("default").await;
    f.chat("second", AgentState::Idle).await;
    super::send_tests::foreign_child(&f).await;
    f.write("a", |tx, chat, _| {
        let mut hidden = super::test_fixture::answer("숨은참새둥지");
        hidden.turn = Some("previous".into());
        super::store::put_item(tx, chat, "older", false, &hidden)?;
        Ok(())
    })
    .await;
    f.apply(
        "a",
        vec![
            started("done"),
            super::apply_fixture::item(
                "log",
                Some("done"),
                false,
                devbox_harness::model::ChatItemBody::Command {
                    command: "hidden-command".into(),
                    folder: Some("/target".into()),
                    output: devbox_harness::model::ChatOutput {
                        text: "숨은참새둥지".into(),
                        left_out: 0,
                    },
                    exit_code: Some(0),
                    status: Default::default(),
                },
            ),
            said("result", "done", false, "only this"),
            completed("done"),
        ],
    )
    .await;
    let own = status(&f, "1").await;
    let other = run(&f, "2", "child_status", json!({"child":"child-2"})).await;
    assert_eq!(other, "There is no child \"child-2\" in this conversation.");
    assert!(own.contains("only this"));
    for reply in [own, other] {
        assert!(
            !reply.contains("숨은참새둥지")
                && !reply.contains("/target")
                && !reply.contains("first")
                && !reply.contains("foreign")
        );
    }
}

async fn running() -> Fixture {
    let f = child("default").await;
    f.apply("a", vec![started("work")]).await;
    assert!(status(&f, "1").await.contains("running"));
    super::send_tests::delivered(&f, "1").await;
    f
}

#[tokio::test]
async fn a_held_answer_ends_when_the_child_does() {
    let f = running().await;
    let from = ask(&f, "2", "child_status", json!({"child":"child-1"})).await;
    let waiting = f.svc.gate.stop(Fault::StatusHolding);
    let deadline = Instant::now() + HOLD;
    let job = tokio::spawn(f.svc.clone().run_call(from));
    waiting.reached().await;
    f.apply("a", vec![completed("work")]).await;
    waiting.release();
    timeout_at(deadline, async {
        job.await.expect("done");
    })
    .await
    .expect("prompt");
    assert!(answer(&f, "2").await.contains("finished"));
}

#[tokio::test]
async fn an_unchanged_child_is_told_after_the_hold() {
    let f = running().await;
    let now = Instant::now();
    assert!(status(&f, "2").await.contains("running"));
    assert!(now.elapsed() >= HOLD);
}

#[tokio::test]
async fn a_waiting_child_is_told_at_once_and_then_held() {
    let f = running().await;
    f.apply("a", vec![approval("ask", Some("work"), "run")])
        .await;
    let text = status(&f, "2").await;
    assert!(text.contains("waiting_for_user\nThe user must answer in Devbox."));
    super::send_tests::delivered(&f, "2").await;
    let now = Instant::now();
    assert_eq!(status(&f, "3").await, text);
    assert!(now.elapsed() >= HOLD);
}

#[tokio::test]
async fn a_cancelled_status_has_no_late_answer() {
    let f = running().await;
    let from = ask(&f, "2", "child_status", json!({"child":"child-1"})).await;
    let job = tokio::spawn(f.svc.clone().run_call(from));
    f.write("p", |tx, chat, _| calls::over(tx, chat, 1, Some("2")))
        .await;
    job.await.expect("done");
    assert!(
        f.write("p", |tx, _, _| calls::pending(tx, "p", 1, "2"))
            .await
            .is_none()
    );
}

pub(super) async fn instructions(f: &Fixture) -> u32 {
    f.svc
        .db
        .read(|tx| {
            tx.query_row(
                "SELECT COUNT(*) FROM agents_instructions WHERE chat='a'",
                [],
                |r| r.get(0),
            )
        })
        .await
        .expect("instructions")
}

#[tokio::test]
async fn a_narrowed_parent_cannot_instruct() {
    let f = child("acceptEdits").await;
    f.write("p", |_, chat, _| {
        chat.record.chosen.permission = Some("read-only".into());
        Ok(())
    })
    .await;
    assert!(send(&f, "1").await.contains("may do more"));
    assert_eq!(instructions(&f).await, 0);
}

#[tokio::test]
async fn the_users_wider_answer_ends_the_parents_reach() {
    let f = child("plan").await;
    f.apply(
        "a",
        vec![event(Event::Chose {
            key: SettingKey::Permission,
            value: Some("acceptEdits".into()),
        })],
    )
    .await;
    assert!(send(&f, "1").await.contains("may do more"));
    assert_eq!(instructions(&f).await, 0);
    again_tests::submit(&f, "a").await.expect("user send");
}

#[tokio::test]
async fn a_child_that_wrote_its_settings_is_the_users() {
    let f = child("default").await;
    let dir = f.svc.paths.home.join("target/.claude");
    std::fs::create_dir_all(&dir).expect("settings");
    std::fs::write(dir.join("settings.json"), "{}").expect("file");
    assert_eq!(
        send(&f, "1").await,
        "The tool settings in the folder of child-1 changed. Only the user can instruct it now."
    );
    assert_eq!(instructions(&f).await, 0);
    again_tests::submit(&f, "a").await.expect("user send");
}

#[tokio::test]
async fn a_child_reopened_meanwhile_gets_nothing() {
    let f = child("default").await;
    let gate = f.svc.gate.stop(Fault::ChildChecked);
    let from = ask(
        &f,
        "1",
        "send_child",
        json!({"child":"child-1","instruction":"late"}),
    )
    .await;
    let job = tokio::spawn(f.svc.clone().run_call(from));
    gate.reached().await;
    f.write("a", |_, chat, _| {
        chat.generation += 1;
        chat.record.process = ChatProcess::Off;
        Ok(())
    })
    .await;
    gate.release();
    job.await.expect("call");
    assert_eq!(instructions(&f).await, 0);
    assert_ne!(answer(&f, "1").await, "Sent.");
}

#[tokio::test]
async fn a_child_in_the_terminal_is_told_so() {
    let f = child("default").await;
    f.write("a", |_, _, task| {
        task.mode = AgentMode::Cli;
        task.was_chat = true;
        Ok(())
    })
    .await;
    assert!(status(&f, "1").await.contains("in_terminal"));
    assert_eq!(send(&f, "2").await, text::TERMINAL);
    assert_eq!(
        run(&f, "3", "stop_child", json!({"child":"child-1"})).await,
        text::TERMINAL
    );
    assert_eq!(instructions(&f).await, 0);
}

#[tokio::test]
async fn a_send_checks_the_parent_when_it_writes() {
    let f = child("default").await;
    let gate = f.svc.gate.stop(Fault::ChildChecked);
    let from = ask(
        &f,
        "1",
        "send_child",
        json!({"child":"child-1","instruction":"late"}),
    )
    .await;
    let job = tokio::spawn(f.svc.clone().run_call(from));
    gate.reached().await;
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Off;
        Ok(())
    })
    .await;
    f.apply("p", vec![completed("turn"), started("new")]).await;
    gate.release();
    job.await.expect("call");
    assert_eq!(answer(&f, "1").await, text::NO_TURN);
    assert_eq!(instructions(&f).await, 0);
}

#[tokio::test]
async fn an_instruction_keeps_its_owner() {
    let f = child("default").await;
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Off;
        Ok(())
    })
    .await;
    let _gate = f.svc.gate.stop(Fault::ReopenStored);
    assert_eq!(send(&f, "1").await, "Sent.");
    let id = "delegate-1-1-p";
    let row = f.row("a").await;
    let generation = row.generation;
    f.svc.chat_write("a",generation,move|tx,chat,task|{
        let (_,mut row)=super::store::instruction(tx,id).expect("lookup").expect("sent");
        let stored=row.stored.as_ref().expect("body");
        assert!(stored.by_parent);
        assert!(matches!(&stored.content,devbox_harness::adapter::ChatContent::Text{text,..} if text.ends_with("\n\n/clear")));
        chat.record.process=ChatProcess::On;
        super::queue::mark_sending(tx,chat,&mut row).expect("sending");
        super::apply::apply(tx,chat,task,vec![event(Event::Accepted{instruction:id.into()})])
    }).await.expect("stored");
    let screen = f
        .svc
        .timeline(GetTimeline {
            resume: vec![],
            id: "a".into(),
            before: None,
            after_change: None,
            limit: None,
        })
        .await
        .expect("timeline");
    assert!(screen.items.iter().any(|item| item.by_parent));
}

#[tokio::test]
async fn only_one_of_four_wakes_a_child() {
    let f = child("default").await;
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Off;
        Ok(())
    })
    .await;
    for (id, number, state) in [("b", 2, AgentState::Running), ("c", 3, AgentState::Idle)] {
        f.chat(id, state).await;
        let dir = f.svc.paths.home.join(id);
        std::fs::create_dir_all(&dir).expect("work");
        f.write(id, move |tx, chat, task| {
            task.delegated_by = Some("p".into());
            task.workdir = dir.display().to_string();
            task.location = TaskLocation::Directory;
            task.project_id = None;
            task.worktree_path = None;
            task.profile = "synth".into();
            chat.record.tool = "synthetic".into();
            chat.record.started = true;
            if id == "c" {
                chat.record.process = ChatProcess::Off;
            }
            tx.execute("UPDATE agents_lines SET used=3", [])?;
            tx.execute(
                "INSERT INTO agents_children(parent,number,line,state,task,request,body)
                SELECT 'p',?1,'p','bound',?2,?2,body FROM agents_children WHERE task='a'",
                rusqlite::params![number, id],
            )?;
            Ok(())
        })
        .await;
    }
    queue_tests::asked(&f, "c", "reserved", SubmitHow::Queue).await;
    queue_tests::changed(&f, "c", QueueChange::Pause)
        .await
        .expect("pause");
    let reopen = ReopenChat {
        id: "c".into(),
        generation: 1,
        stop_running: false,
        confirmed: None,
        trust: None,
        ask_again: false,
    };
    let resume = ChangeQueue {
        id: "c".into(),
        generation: 1,
        change: QueueChange::Resume,
        trust: None,
        stop_running: false,
        confirmed: None,
    };
    let gate = f.svc.gate.stop(Fault::ReopenStored);
    let sent = ask(
        &f,
        "1",
        "send_child",
        json!({"child":"child-1","instruction":"more"}),
    )
    .await;
    let job = tokio::spawn(f.svc.clone().run_call(sent));
    let svc = f.svc.clone();
    let window = tokio::spawn(async move { svc.reopen(reopen).await.map(|_| ()) });
    let svc = f.svc.clone();
    let button = tokio::spawn(async move { svc.change_queue(resume).await.map(|_| ()) });
    let svc = f.svc.clone();
    let direct = tokio::spawn(async move { svc.submit(again_tests::send("a")).await.map(|_| ()) });
    gate.reached().await;
    assert_eq!(
        f.svc
            .db
            .read(|tx| Ok(seats::running(tx, "p", None)?.len()))
            .await
            .expect("count"),
        2
    );
    // Let the other actor make both decisions while the winner still owns the seat.
    let a_won = f.row("a").await.generation == 2;
    let (window, button, direct) = if a_won {
        let (window, button) = tokio::join!(window, button);
        gate.release();
        job.await.expect("parent");
        (window, button, direct.await)
    } else {
        let (parent, direct) = tokio::join!(job, direct);
        parent.expect("parent");
        gate.release();
        (window.await, button.await, direct)
    };
    let parent = answer(&f, "1").await;
    let mut won = usize::from(parent == "Sent.");
    assert!(won == 1 || parent.contains("2 children") || (a_won && parent.contains("not stopped")));
    for (job, same) in [(window, !a_won), (button, !a_won), (direct, a_won)] {
        match job.expect("answered") {
            Ok(()) => won += 1,
            Err(Fail::Domain(AgentsError::SeatsFull { .. })) => {}
            Err(Fail::Domain(AgentsError::ChatChanged { .. } | AgentsError::TurnRunning {}))
                if same => {}
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(won, 1);
}

#[tokio::test]
async fn a_removed_target_and_a_resting_child_do_nothing() {
    let f = child("default").await;
    f.write("p", |tx, _, _| {
        tx.execute_batch("UPDATE agents_delegation SET body=json_set(body,'$.pairs',json('[]'))")
    })
    .await;
    assert_eq!(
        send(&f, "1").await,
        "There is no target \"t1\". Call list_targets."
    );
    let reply = run(&f, "2", "stop_child", json!({"child":"child-1"})).await;
    assert_eq!(reply, "child-1 is not doing anything.");
    assert_eq!(instructions(&f).await, 0);
}

#[tokio::test]
async fn off_lists_no_targets_and_cannot_start() {
    let f = setup().await;
    f.write("p", |tx, _, _| {
        tx.execute_batch("UPDATE agents_delegation SET enabled=0")
    })
    .await;
    let targets = run(&f, "1", "list_targets", json!({})).await;
    let parsed: serde_json::Value = serde_json::from_str(&targets).expect("list");
    assert_eq!(parsed["off"], true);
    assert_eq!(parsed["targets"], json!([]));
    f.write("p", |tx, chat, _| {
        let request = devbox_harness::delegate::Asked {
            name: "start_child".into(),
            call: "2".into(),
            arguments: json!({"target":"t1","instruction":"go"}).to_string(),
        };
        assert!(matches!(
            calls::asked(tx, chat, &request)?,
            calls::AskedAs::Again(Some(_))
        ));
        Ok(())
    })
    .await;
    assert_eq!(answer(&f, "2").await, text::OFF);
}
