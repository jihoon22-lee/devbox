use super::{
    again_tests,
    apply_fixture::{completed, started},
    fault::Fault,
    model::*,
    requests,
    test_fixture::Fixture,
};
use crate::{
    delegation::{
        calls::{self, AskedAs, Why},
        seats::Caller,
        seats_tests, stop,
        store::delegation,
        text,
    },
    state::AgentState,
};
use devbox_harness::delegate::Asked;
use serde_json::json;

pub(super) async fn setup() -> Fixture {
    let f = seats_tests::fixture().await;
    f.write("p", |tx, _, _| tx.execute_batch("DELETE FROM agents_calls"))
        .await;
    f
}

pub(super) async fn ask(f: &Fixture, call: &str, name: &str, args: serde_json::Value) -> Caller {
    let request = Asked {
        call: call.into(),
        name: name.into(),
        arguments: args.to_string(),
    };
    f.write("p", move |tx, chat, _| {
        let AskedAs::New(from) = calls::asked(tx, chat, &request)? else {
            panic!("not a new call")
        };
        Ok(from)
    })
    .await
}

pub(super) async fn answer(f: &Fixture, id: &str) -> String {
    let id = id.to_owned();
    f.svc
        .db
        .read(move |tx| Ok(calls::pending(tx, "p", 1, &id)?.expect("answered").text))
        .await
        .expect("read")
}

pub(super) async fn run(f: &Fixture, id: &str, name: &str, args: serde_json::Value) -> String {
    let from = ask(f, id, name, args).await;
    f.svc.clone().run_call(from).await;
    answer(f, id).await
}

pub(super) async fn start(f: &Fixture, id: &str) -> Caller {
    ask(
        f,
        id,
        "start_child",
        json!({"target":"t1","instruction":"inspect"}),
    )
    .await
}

async fn counts(f: &Fixture) -> (u32, u32, u32) {
    f.svc.db.read(|tx| tx.query_row("SELECT used,
        (SELECT count(*) FROM agents_children WHERE state='held'),
        (SELECT count(*) FROM agents_children WHERE state='bound') FROM agents_lines WHERE line='p'",
        [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))).await.expect("counts")
}

#[tokio::test]
async fn the_same_call_is_answered_once() {
    let f = setup().await;
    let _gate = f.svc.gate.stop(Fault::ChildPrepare);
    let from = start(&f, "1").await;
    tokio::join!(
        f.svc.clone().run_call(from.clone()),
        f.svc.clone().run_call(from)
    );
    let text = answer(&f, "1").await;
    assert_eq!(
        text,
        "Started child-1 in \"read\" (Claude Code). It is preparing. Call child_status."
    );
    for _ in 0..2 {
        let again = f
            .write("p", |tx, chat, _| {
                calls::asked(
                    tx,
                    chat,
                    &Asked {
                        call: "1".into(),
                        name: "start_child".into(),
                        arguments: json!({"target":"t1","instruction":"inspect"}).to_string(),
                    },
                )
            })
            .await;
        let AskedAs::Again(Some(reply)) = again else {
            panic!("missing replay")
        };
        assert_eq!(reply.text, text);
    }
    assert_eq!(counts(&f).await, (1, 0, 1));
    f.write("p", |tx, _, _| {
        let (_, first) = super::store::instruction(
            tx,
            &tx.query_row("SELECT request FROM agents_children", [], |r| {
                r.get::<_, String>(0)
            })?,
        )?
        .expect("first");
        assert!(first.stored.expect("stored").by_parent);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn another_content_is_refused() {
    let f = setup().await;
    start(&f, "1").await;
    f.write("p", |tx, chat, _| {
        let other = calls::asked(
            tx,
            chat,
            &Asked {
                call: "1".into(),
                name: "list_targets".into(),
                arguments: "{}".into(),
            },
        )?;
        assert!(matches!(
            other,
            AskedAs::Other("The call could not be read.")
        ));
        Ok(())
    })
    .await;
    assert_eq!(counts(&f).await, (0, 0, 0));
}

#[tokio::test]
async fn an_answered_text_is_not_kept() {
    let f = setup().await;
    let from = start(&f, "1").await;
    f.write("p", move |tx, chat, _| {
        assert!(calls::answer(tx, &from, "hidden")?);
        calls::told(tx, chat, 1, "1")?;
        assert!(!calls::answer(tx, &from, "late")?);
        let body: String = tx.query_row(
            "SELECT body FROM agents_calls WHERE state='told'",
            [],
            |r| r.get(0),
        )?;
        assert!(!body.contains("hidden") && !body.contains("inspect"));
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn four_changes_keep_receipt_order_while_reads_go_first() {
    let f = setup().await;
    let _prepare = f.svc.gate.stop(Fault::ChildPrepare);
    let held = f.svc.gate.stop(Fault::SeatHeld);
    let mut calls = vec![];
    for id in ["9", "10", "2", "3"] {
        calls.push(start(&f, id).await);
    }
    let jobs = calls
        .into_iter()
        .rev()
        .map(|from| tokio::spawn(f.svc.clone().run_call(from)))
        .collect::<Vec<_>>();
    held.reached().await;
    let list = run(&f, "read", "list_targets", json!({})).await;
    let list: serde_json::Value = serde_json::from_str(&list).expect("targets");
    assert_eq!(list["running"], 1);
    assert_eq!(list["startsLeft"], 2);
    assert_eq!(list["targets"][0]["available"], true);
    assert!(
        !list
            .to_string()
            .contains(&*f.svc.paths.home.display().to_string())
    );
    held.release();
    for job in jobs {
        job.await.expect("call");
    }
    for (id, prefix) in [
        ("9", "Started child-1"),
        ("10", "Started child-2"),
        ("2", "2 children"),
        ("3", "2 children"),
    ] {
        assert!(answer(&f, id).await.starts_with(prefix));
    }
    assert_eq!(counts(&f).await, (2, 0, 2));
}

#[tokio::test]
async fn a_call_before_its_turn_belongs_to_it() {
    let f = setup().await;
    f.write("p", |_, chat, _| {
        chat.record.turn = None;
        chat.record.awaiting_turn = Some("incoming".into());
        Ok(())
    })
    .await;
    let held = f.svc.gate.stop(Fault::SeatHeld);
    let call = tokio::spawn(f.svc.clone().run_call(start(&f, "early").await));
    f.apply("p", vec![started("next")]).await;
    held.reached().await;
    f.apply("p", vec![completed("next")]).await;
    held.release();
    call.await.expect("early");
    assert_eq!(answer(&f, "early").await, text::NO_TURN);
    assert_eq!(counts(&f).await, (0, 0, 0));
    f.write("p", |tx, chat, _| {
        calls::asked(
            tx,
            chat,
            &Asked {
                call: "late".into(),
                name: "list_targets".into(),
                arguments: "{}".into(),
            },
        )?;
        Ok(())
    })
    .await;
    assert_eq!(answer(&f, "late").await, text::NO_TURN);
}

async fn interrupt(f: &Fixture) {
    f.write("p", |tx, chat, _| {
        requests::interrupt(
            tx,
            chat,
            &InterruptChat {
                children: None,
                id: "p".into(),
                generation: 1,
                what: InterruptWhat::Everything {},
            },
            true,
        )
        .expect("stop");
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn work_that_was_stopped_does_not_start() {
    for stopped in [true, false] {
        let f = setup().await;
        let _gate = f.svc.gate.stop(Fault::ChildPrepare);
        let a = start(&f, "first").await;
        f.svc.clone().run_call(a).await;
        let child = f
            .svc
            .db
            .read(|tx| {
                tx.query_row("SELECT task FROM agents_children", [], |r| {
                    r.get::<_, String>(0)
                })
            })
            .await
            .expect("child");
        f.svc
            .chat_write(&child, 0, |_, chat, task| {
                task.state = AgentState::Idle;
                chat.record.direct = None;
                chat.record.process = ChatProcess::On;
                Ok(())
            })
            .await
            .expect("rest");
        let before = f.dump(&child).await;
        let held = f.svc.gate.stop(Fault::SeatHeld);
        let mut jobs = vec![tokio::spawn(f.svc.clone().run_call(start(&f, "1").await))];
        held.reached().await;
        for from in [
            start(&f, "2").await,
            ask(
                &f,
                "3",
                "send_child",
                json!({"child":"child-1","instruction":"later"}),
            )
            .await,
            ask(&f, "4", "stop_child", json!({"child":"child-1"})).await,
        ] {
            jobs.push(tokio::spawn(f.svc.clone().run_call(from)));
        }
        if stopped {
            interrupt(&f).await;
        }
        f.apply("p", vec![completed("turn"), started("new")]).await;
        held.release();
        for job in jobs {
            job.await.expect("joined");
        }
        for n in 1..=4 {
            assert_eq!(
                answer(&f, &n.to_string()).await,
                if stopped {
                    text::STOPPED
                } else {
                    text::NO_TURN
                }
            );
        }
        assert_eq!(counts(&f).await, (1, 0, 1));
        assert_eq!(before, f.dump(&child).await);
    }
}

#[tokio::test]
async fn each_waiting_call_is_settled_by_what_exists() {
    for why in [Why::Stopped, Why::NoTurn, Why::Restarted, Why::Off] {
        for point in [Fault::SeatHeld, Fault::SeatBound] {
            let f = setup().await;
            let _prepare = f.svc.gate.stop(Fault::ChildPrepare);
            let gate = f.svc.gate.stop(point);
            let first = start(&f, "1").await;
            let job = tokio::spawn(f.svc.clone().run_call(first.clone()));
            gate.reached().await;
            let sent = ask(
                &f,
                "2",
                "send_child",
                json!({"child":"child-2","instruction":"more"}),
            )
            .await;
            for (id, name, args) in [
                ("3", "stop_child", json!({"child":"child-2"})),
                ("4", "list_targets", json!({})),
                ("5", "child_status", json!({"child":"child-2"})),
                (
                    "6",
                    "send_child",
                    json!({"child":"child-2","instruction":"none"}),
                ),
                ("7", "stop_child", json!({"child":"child-3"})),
                (
                    "8",
                    "start_child",
                    json!({"target":"t1","instruction":"none"}),
                ),
            ] {
                ask(&f, id, name, args).await;
            }
            f.chat("a", AgentState::Idle).await;
            let paths = f.svc.paths.clone();
            f.write("a",move |tx,chat,task|{
                task.delegated_by=Some("p".into());
                tx.execute_batch("INSERT INTO agents_children(parent,number,line,state,task,request,body)
                  SELECT 'p',2,'p','bound','a','r',json_set(body,'$.call','old')
                  FROM agents_children WHERE number=1")?;
                let mut request=again_tests::send("a");
                request.request_id=calls::request_id(&sent);
                super::submit::submit(tx,chat,task,&request,Default::default(),&paths,true).expect("submit");
                tx.execute("UPDATE agents_instructions SET body=json_set(body,'$.byParent',json('true')) WHERE chat='a'",[])?;
                tx.execute("UPDATE agents_children SET halt_ms=17 WHERE task='a'",[])?;
                Ok(())
            }).await;
            match why {
                Why::Off => {
                    f.write("p", |tx, chat, _| {
                        crate::delegation::settings::disable(tx, chat)
                    })
                    .await
                }
                Why::Stopped => interrupt(&f).await,
                Why::NoTurn => f.apply("p", vec![completed("turn")]).await,
                Why::Restarted => {
                    let (again, _) = f.svc.db.write(calls::restore).await.expect("restore");
                    assert_eq!(again.len(), 2);
                    for from in again {
                        f.svc.clone().run_call(from).await;
                    }
                }
            }
            gate.release();
            job.await.expect("start");
            if point == Fault::SeatBound {
                assert!(answer(&f, "1").await.starts_with("Started child-1"));
                if why == Why::Stopped {
                    assert!(
                        f.write("p", |tx, _, _| tx.query_row(
                            "SELECT halt_ms IS NOT NULL FROM agents_children WHERE number=1",
                            [],
                            |r| r.get::<_, bool>(0)
                        ))
                        .await
                    );
                }
            } else {
                assert_eq!(answer(&f, "1").await, why.text());
            }
            assert_eq!(answer(&f, "2").await, "Sent.");
            assert_eq!(answer(&f, "3").await, "Stopping.");
            for id in ["4", "5"] {
                if why == Why::Off {
                    assert!(
                        f.write("p", move |tx, _, _| Ok(
                            calls::pending(tx, "p", 1, id)?.is_none()
                        ))
                        .await
                    );
                } else {
                    assert_eq!(answer(&f, id).await == why.text(), why != Why::Restarted);
                }
            }
            for id in ["6", "7", "8"] {
                assert_eq!(answer(&f, id).await, why.text());
            }
            assert_eq!(counts(&f).await.1, 0);
            f.write("p", move |tx, _, _| {
                assert!(!calls::answer(tx, &first, "late")?);
                Ok(())
            })
            .await;
        }
    }
}

#[tokio::test]
async fn a_refusal_is_told_to_the_parents_screen() {
    let f = setup().await;
    let folder = f.svc.paths.home.join("target/.claude");
    std::fs::create_dir_all(&folder).expect("settings");
    let file = folder.join("settings.json");
    std::fs::write(&file, "{}").expect("changed");
    let mut changes = f.svc.hub.subscribe("agents.changed");
    f.svc.clone().run_call(start(&f, "1").await).await;
    assert!(
        answer(&f, "1")
            .await
            .contains("the tool settings in its folder changed")
    );
    let refused = f
        .write("p", |tx, _, _| {
            Ok(delegation(tx, "p")?.expect("row").stored.refused)
        })
        .await
        .expect("refusal");
    assert_eq!(refused.name, "read");
    assert!(matches!(
        refused.why,
        crate::delegation::RefusedWhy::Confirm {
            recheck: crate::delegation::Recheck::Settings
        }
    ));
    assert_eq!(parent_events(&mut changes), 1);
    std::fs::remove_file(file).expect("restore");
    let _gate = f.svc.gate.stop(Fault::ChildPrepare);
    f.svc.clone().run_call(start(&f, "2").await).await;
    assert!(answer(&f, "2").await.starts_with("Started"));
    assert!(
        f.write("p", |tx, _, _| Ok(delegation(tx, "p")?
            .expect("row")
            .stored
            .refused))
            .await
            .is_none()
    );
    // A held seat, the binding, then the cleared refusal.
    assert_eq!(parent_events(&mut changes), 3);
}

fn parent_events(changes: &mut devbox_core::HubReceiver) -> usize {
    use futures::FutureExt;
    let mut count = 0;
    while let Some(Some(devbox_core::HubMessage::Event { payload, .. })) =
        changes.recv().now_or_never()
    {
        if serde_json::from_str::<crate::AgentsChanged>(&payload)
            .expect("change")
            .id
            == "p"
        {
            count += 1;
        }
    }
    count
}

#[tokio::test]
async fn a_parent_stop_settles_unstarted_calls_in_the_same_write() {
    let f = seats_tests::fixture().await;
    f.write("p", |tx, chat, _| {
        stop::stop_with_children(tx, chat, 1)?;
        let count: u32 = tx.query_row(
            "SELECT COUNT(*) FROM agents_calls WHERE state='answered' AND json_extract(body,'$.text')='The user stopped this conversation. Nothing was done.'",
            [], |r| r.get(0))?;
        assert_eq!(count, 6);
        Ok(())
    }).await;
}

#[tokio::test]
async fn a_finished_instruction_cannot_lend_its_call_to_the_next_turn() {
    let f = setup().await;
    f.write("p", |_, chat, _| {
        chat.record.turn = None;
        chat.record.awaiting_turn = Some("no-turn".into());
        Ok(())
    })
    .await;
    let early = start(&f, "1").await;
    let finished = devbox_harness::adapter::Event::Finished {
        instruction: "no-turn".into(),
    };
    f.apply(
        "p",
        vec![super::apply_fixture::event(finished), started("later")],
    )
    .await;
    f.svc.clone().run_call(early).await;
    assert_eq!(answer(&f, "1").await, text::NO_TURN);
    assert_eq!(counts(&f).await, (0, 0, 0));
}

#[tokio::test]
async fn an_actor_is_told_only_after_commit() {
    let f = setup().await;
    let (actor, mut messages) = tokio::sync::mpsc::unbounded_channel();
    super::locked(&f.svc.chats.actors).insert("p".into(), actor);
    let from = ask(&f, "1", "list_targets", json!({})).await;
    let job = tokio::spawn(f.svc.clone().run_call(from));
    let Some(super::actor::ActorMessage::Tell { call }) = messages.recv().await else {
        panic!("no answer")
    };
    f.write("p", move |tx, chat, _| {
        let reply = calls::pending(tx, "p", 1, &call)?.expect("committed");
        assert!(!reply.error);
        calls::told(tx, chat, 1, &call)
    })
    .await;
    job.await.expect("call");
}

#[tokio::test]
async fn a_reused_turn_number_cannot_expose_a_previous_answer() {
    let f = setup().await;
    f.write("p", |tx, chat, _| {
        let mut item = super::test_fixture::answer("previous");
        item.turn = Some("1".into());
        super::store::put_item(tx, chat, "older", false, &item)?;
        assert_eq!(super::store::last_answer_in(tx, "p", "1", Some(2))?, None);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn switching_back_on_does_not_resume_queued_starts() {
    let f = setup().await;
    let _prepare = f.svc.gate.stop(Fault::ChildPrepare);
    let held = f.svc.gate.stop(Fault::SeatHeld);
    let first = tokio::spawn(f.svc.clone().run_call(start(&f, "1").await));
    held.reached().await;
    let second = tokio::spawn(f.svc.clone().run_call(start(&f, "2").await));
    f.write("p", |tx, chat, _| {
        crate::delegation::settings::disable(tx, chat)
    })
    .await;
    f.write("p", |tx, _, _| {
        tx.execute_batch("UPDATE agents_delegation SET enabled=1,version=version+1")
    })
    .await;
    held.release();
    first.await.expect("first");
    second.await.expect("second");
    assert_eq!(counts(&f).await, (0, 0, 0));
    for call in ["1", "2"] {
        assert!(answer(&f, call).await.contains("switched off"));
    }
}
