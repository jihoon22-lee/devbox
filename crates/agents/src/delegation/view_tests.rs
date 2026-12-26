use super::{
    again_tests::family,
    apply_fixture::{approval, completed, said, started},
    calls_tests::{setup, start},
    fault::Fault,
    test_fixture::Fixture,
};
use crate::{
    AgentChild, AgentChildren, AgentMode, ChatProcess, ChildState, GetAgent, GetChild,
    TaskLocation,
    delegation::{RESULT, result::state_of},
    state::AgentState,
};

async fn list(f: &Fixture, id: &str) -> AgentChildren {
    let before = f.svc.db.rev();
    let rows = f
        .svc
        .children(GetAgent { id: id.into() })
        .await
        .expect("list");
    assert_eq!(f.svc.db.rev(), before);
    rows
}

async fn first(f: &Fixture) -> AgentChild {
    list(f, "p").await.children.remove(0)
}

#[tokio::test]
async fn every_child_state_comes_from_the_seat() {
    use ChildState::*;
    for state in [
        Preparing, Running, Waiting, Paused, Stopping, Unsure, Finished, Failed, Stopped,
        InTerminal, Closed, Deleted,
    ] {
        let f = family().await;
        f.write("a", move |tx, chat, task| {
            match state {
                Preparing => task.state = AgentState::Preparing,
                Running => task.state = AgentState::Running,
                Waiting => task.state = AgentState::Waiting,
                Paused => chat.record.child_instruction = Some("held".into()),
                Stopping => {
                    task.state = AgentState::Running;
                    tx.execute("UPDATE agents_children SET halt_ms=3 WHERE task='a'", [])?;
                }
                Unsure => chat.record.process = ChatProcess::Unknown,
                Finished => {}
                Failed => {
                    task.state = AgentState::Failed;
                    chat.record.process = ChatProcess::Off;
                }
                Stopped => {
                    chat.record.sends = 1;
                    chat.record.stopped = 1;
                }
                InTerminal => {
                    task.mode = AgentMode::Cli;
                    task.was_chat = true;
                }
                Closed => task.state = AgentState::Closed,
                Deleted => {
                    tx.execute("UPDATE agents_children SET task=NULL WHERE task='a'", [])?;
                }
            }
            Ok(())
        })
        .await;
        let row = first(&f).await;
        assert_eq!(row.state, state);
        assert_eq!(
            f.svc
                .db
                .read(|tx| state_of(tx, "p", 1))
                .await
                .expect("state"),
            Some(state)
        );
        if state == Deleted {
            assert!(row.task.is_none() && row.title.is_none() && row.folder.is_none());
        }
    }
}

#[tokio::test]
async fn a_child_says_where_it_works() {
    let f = setup().await;
    let _prepare = f.svc.gate.stop(Fault::ChildPrepare);
    let held = f.svc.gate.stop(Fault::SeatHeld);
    let job = tokio::spawn(f.svc.clone().run_call(start(&f, "1").await));
    held.reached().await;
    let list = list(&f, "p").await;
    assert!(list.enabled);
    assert_eq!(
        (list.running, list.used, list.limit, list.running_limit),
        (1, 1, 3, 2)
    );
    let row = &list.children[0];
    assert_eq!(row.state, ChildState::Preparing);
    assert_eq!(row.name, "read");
    assert_eq!(row.profile, "claude");
    assert!(
        row.location.is_none()
            && row.folder.is_none()
            && row.branch.is_none()
            && row.task.is_none()
    );
    held.release();
    job.await.expect("bound");
    let row = first(&f).await;
    assert_eq!(row.location, Some(TaskLocation::Directory));
    assert_eq!(
        row.folder,
        Some(f.svc.paths.home.join("target").display().to_string())
    );
    assert_eq!(row.branch, None);
    assert!(row.task.is_some());
    let f = family().await;
    let row = first(&f).await;
    assert_eq!(row.location, Some(TaskLocation::Worktree));
    assert_eq!(row.folder.as_deref(), Some("/owned/work"));
    assert_eq!(row.branch.as_deref(), Some("agent/x"));
}

#[tokio::test]
async fn the_budget_is_shared_but_the_results_are_not() {
    let f = family().await;
    f.chat("next", AgentState::Idle).await;
    f.write("next",|tx,_,_|tx.execute_batch(
        "INSERT INTO agents_delegation SELECT 'next',line,1,0,body FROM agents_delegation WHERE parent='p';
         INSERT INTO agents_children(parent,number,line,state,request,body) VALUES('p',4,'l','returned','back','{}');"
    )).await;
    f.apply(
        "a",
        vec![
            started("one"),
            said("answer", "one", false, "private"),
            completed("one"),
        ],
    )
    .await;
    let next = list(&f, "next").await;
    assert_eq!((next.used, next.running), (3, 1));
    assert!(next.children.is_empty() && next.news.is_empty());
    assert_eq!(list(&f, "p").await.children.len(), 3);
    assert!(
        f.svc
            .child_result(GetChild {
                news: None,
                id: "next".into(),
                number: 1
            })
            .await
            .is_err()
    );
    assert!(
        f.svc
            .child_result(GetChild {
                news: None,
                id: "p".into(),
                number: 4
            })
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_reply_in_flight_needs_no_second_answer() {
    use super::requests_tests::{answer, choice};
    use devbox_harness::model::ChatChoice;
    let f = family().await;
    f.apply(
        "a",
        vec![started("turn"), approval("one", Some("turn"), "first")],
    )
    .await;
    answer(&f, "a", "one", choice(ChatChoice::Refuse))
        .await
        .expect("respond");
    let row = first(&f).await;
    assert_eq!((row.state, row.request), (ChildState::Running, None));
    assert_eq!(list(&f, "p").await.running, 2);
    f.apply("a", vec![approval("two", Some("turn"), "second")])
        .await;
    let row = first(&f).await;
    assert_eq!((row.state, row.request), (ChildState::Waiting, Some(2)));
}

#[tokio::test]
async fn elapsed_time_starts_with_the_running_turn() {
    let f = family().await;
    f.apply(
        "a",
        vec![started("first"), completed("first"), started("follow")],
    )
    .await;
    assert_eq!(
        first(&f).await.since_ms,
        f.row("a").await.record.turn.expect("turn").started_ms
    );
}

#[tokio::test]
async fn the_oldest_request_and_only_the_final_answer_are_shown() {
    let f = family().await;
    f.apply(
        "a",
        vec![
            started("one"),
            approval("ask", Some("one"), "first"),
            approval("ask2", Some("one"), "second"),
        ],
    )
    .await;
    let row = first(&f).await;
    assert_eq!(row.state, ChildState::Waiting);
    assert_eq!(row.request, Some(1));
    let raw = format!("{}tail", "달".repeat(14000));
    f.apply(
        "a",
        vec![said("answer", "one", false, &raw), completed("one")],
    )
    .await;
    let row = first(&f).await;
    assert_eq!(row.request, None);
    assert_eq!(row.answer, Some("달".repeat(200)));
    let result = f
        .svc
        .child_result(GetChild {
            news: None,
            id: "p".into(),
            number: 1,
        })
        .await
        .expect("app result");
    assert_eq!(result.shortened_from, Some(raw.len() as u64));
    let text = result.text.expect("answer");
    assert!(text.len() <= RESULT && text.starts_with("달") && text.ends_with("tail"));
}
