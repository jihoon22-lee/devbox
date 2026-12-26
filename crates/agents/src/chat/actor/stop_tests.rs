//! Stops on an open connection, including turns and requests arriving after Halt.
mod backstop;

use super::{
    Actor, ActorMessage, Ask,
    idle_tests::{Host, hosted},
    waits_tests::says,
    wake_tests::{child, resume},
};
use crate::{
    AgentsError,
    chat::{
        again_tests::{family, send},
        apply_fixture::{approval, said, started},
        model::*,
        queue_tests::{asked, queue},
        requests_tests::request,
        settings_folder_tests::held_back,
        test_fixture::Fixture,
        wire::{CompactChat, TrustAnswer, TrustChoice},
    },
};
use devbox_harness::model::{ChatAnswer, ChatChoice, RequestState};
use devbox_protocol::Fail;
use serde_json::{Value, json};
use tokio::{
    sync::oneshot,
    time::{Duration, timeout},
};

async fn live() -> (Fixture, Actor, Host) {
    let f = family().await;
    let mut actor = child(&f, ChatProcess::On).await;
    let host = hosted(&f, &mut actor, true, true).await;
    (f, actor, host)
}

async fn next(host: &mut Host) -> Value {
    let line = timeout(Duration::from_secs(10), host.lines.recv())
        .await
        .expect("in time")
        .expect("command");
    serde_json::from_str::<Value>(&line).expect("command")["command"].clone()
}

async fn mark(f: &Fixture) {
    f.svc
        .db
        .write(|tx| tx.execute("UPDATE agents_children SET halt_ms=5 WHERE task='a'", []))
        .await
        .expect("mark");
}

async fn halt(actor: &mut Actor) {
    let (reply, result) = oneshot::channel();
    actor.handle(ActorMessage::Halt { reply }).await;
    result.await.expect("reply").expect("halt");
}

async fn everything(actor: &mut Actor, generation: u32) -> crate::service::Result<()> {
    let (reply, result) = oneshot::channel();
    let request = InterruptChat {
        children: None,
        id: "a".into(),
        generation,
        what: InterruptWhat::Everything {},
    };
    actor
        .handle(ActorMessage::Interrupt { request, reply })
        .await;
    result.await.expect("reply")
}

async fn send_now(actor: &mut Actor, request: SubmitInstruction) {
    let (reply, result) = oneshot::channel();
    actor.handle(ActorMessage::Submit { request, reply }).await;
    result.await.expect("reply").expect("send");
}

async fn stopped_once(f: &Fixture, actor: &mut Actor, host: &mut Host, seq: u64, quiet: bool) {
    let turn = json!({"turn":"second","by":"user","quiet":quiet}).to_string();
    says(host, actor, seq, "turnStarted", &turn).await;
    assert!(f.row("a").await.record.interrupting);
    assert_eq!(
        next(host).await,
        json!({"type":"interrupt","turn":"second"})
    );
    let writes = f.row("a").await.record.sent_write;
    says(host, actor, seq + 1, "turnStarted", &turn).await;
    halt(actor).await;
    assert_eq!(f.row("a").await.record.sent_write, writes);
}

#[tokio::test]
async fn a_held_steer_opens_another_turn_on_the_same_link() {
    let (f, mut actor, mut host) = live().await;
    f.apply("a", vec![started("first")]).await;
    let mut steer = send("a");
    steer.how = SubmitHow::Steer {
        turn: "first".into(),
    };
    send_now(&mut actor, steer).await;
    assert_eq!(next(&mut host).await["type"], "steer");
    says(
        &host,
        &mut actor,
        1,
        "waiting",
        r#"{"instruction":"send-a"}"#,
    )
    .await;
    mark(&f).await;
    halt(&mut actor).await;
    assert_eq!(next(&mut host).await["turn"], "first");
    says(
        &host,
        &mut actor,
        2,
        "turnEnded",
        r#"{"turn":"first","end":{"type":"interrupted"}}"#,
    )
    .await;
    assert_eq!(
        f.instruction("send-a").await.state,
        InstructionState::Sending
    );
    says(
        &host,
        &mut actor,
        3,
        "accepted",
        r#"{"instruction":"send-a"}"#,
    )
    .await;
    stopped_once(&f, &mut actor, &mut host, 4, false).await;
}

#[tokio::test]
async fn the_quiet_turn_of_a_compaction_is_stopped_on_the_same_link() {
    let (f, mut actor, mut host) = live().await;
    actor
        .asked(Ask::compact(CompactChat {
            id: "a".into(),
            generation: 1,
        }))
        .await
        .expect("compact");
    assert_eq!(next(&mut host).await["type"], "compact");
    mark(&f).await;
    halt(&mut actor).await;
    stopped_once(&f, &mut actor, &mut host, 1, true).await;
}

#[tokio::test]
async fn a_tool_refusal_is_not_an_unwritten_interrupt() {
    let (f, mut actor, mut host) = live().await;
    f.apply("a", vec![started("first")]).await;
    mark(&f).await;
    halt(&mut actor).await;
    assert_eq!(next(&mut host).await["turn"], "first");
    let writes = f.row("a").await.record.sent_write;
    says(
        &host,
        &mut actor,
        1,
        "interruptFailed",
        r#"{"turn":"first"}"#,
    )
    .await;
    actor.commit(true).await;
    let record = f.row("a").await.record;
    assert_eq!(record.sent_write, writes);
    assert!(!record.interrupting && record.stopping.is_none());
}

#[tokio::test]
async fn a_late_halt_leaves_the_new_direct_instruction_alone() {
    let (f, mut actor, mut host) = live().await;
    f.apply("a", vec![started("old")]).await;
    asked(&f, "a", "waiting", SubmitHow::Queue).await;
    mark(&f).await;
    says(
        &host,
        &mut actor,
        1,
        "turnEnded",
        r#"{"turn":"old","end":{"type":"completed"}}"#,
    )
    .await;
    send_now(&mut actor, send("a")).await;
    assert_eq!(next(&mut host).await["id"], "send-a");
    halt(&mut actor).await;
    says(
        &host,
        &mut actor,
        2,
        "accepted",
        r#"{"instruction":"send-a"}"#,
    )
    .await;
    says(
        &host,
        &mut actor,
        3,
        "turnStarted",
        r#"{"turn":"new","by":"user","quiet":false}"#,
    )
    .await;
    let record = f.row("a").await.record;
    assert_eq!(record.sent_write, 1);
    assert_eq!(record.stopping, None);
    assert_eq!(record.paused, Some(PauseReason::Interrupted));
}

#[tokio::test]
async fn a_preparing_child_opens_without_its_first_instruction() {
    let f = family().await;
    let mut actor = child(&f, ChatProcess::Starting).await;
    asked(&f, "a", "first", SubmitHow::Send).await;
    let host = hosted(&f, &mut actor, false, true).await;
    mark(&f).await;
    halt(&mut actor).await;
    says(
        &host,
        &mut actor,
        1,
        "opened",
        r#"{"conversation":"c","replaced":false}"#,
    )
    .await;
    actor.commit(true).await;
    let record = f.row("a").await.record;
    assert_eq!(record.process, ChatProcess::On);
    assert_eq!(record.sent_write, 0);
    assert_eq!(record.paused, Some(PauseReason::Interrupted));
    assert_eq!(f.instruction("first").await.state, InstructionState::Queued);
}

#[tokio::test]
async fn an_outdated_stop_keeps_the_text_save_deadline() {
    let (f, mut actor, host) = live().await;
    f.apply("a", vec![started("first"), said("key", "first", true, "a")])
        .await;
    says(
        &host,
        &mut actor,
        1,
        "append",
        r#"{"key":"key","text":"b"}"#,
    )
    .await;
    let deadline = actor
        .link
        .as_ref()
        .expect("connected")
        .save_at
        .expect("deadline");
    assert!(matches!(
        everything(&mut actor, 2).await,
        Err(Fail::Domain(AgentsError::ChatChanged { .. }))
    ));
    assert_eq!(
        actor.link.as_ref().expect("connected").save_at,
        Some(deadline)
    );
    actor.commit(true).await;
    assert!(f.dump("a").await.iter().any(|row| row.contains("\"ab\"")));
}

#[tokio::test]
async fn answering_for_the_folder_does_not_resume_an_interrupted_queue() {
    let f = Fixture::new();
    held_back(&f, None).await;
    let folder = f.svc.paths.home.join("work");
    std::fs::create_dir_all(folder.join(".synthetic")).expect("folder");
    std::fs::write(folder.join(".synthetic/config.json"), "{}").expect("settings");
    f.write("a", move |_, chat, task| {
        task.workdir = folder.display().to_string();
        task.location = crate::TaskLocation::Directory;
        task.profile = "synth".into();
        chat.record.tool = "synthetic".into();
        Ok(())
    })
    .await;
    let mut actor = Actor::new(
        f.svc.clone(),
        "a".into(),
        tokio::sync::mpsc::unbounded_channel().1,
    );
    let mut host = hosted(&f, &mut actor, true, true).await;
    assert_eq!(queue(&f, "a").await.paused, Some(PauseReason::Trust));
    everything(&mut actor, 1).await.expect("stop");
    let Err(Fail::Domain(AgentsError::FolderTrust { digest, .. })) =
        actor.trusted(None, false).await
    else {
        panic!("folder question")
    };
    let mut direct = send("a");
    direct.trust = Some(TrustAnswer {
        digest,
        answer: TrustChoice::Use,
    });
    send_now(&mut actor, direct).await;
    assert_eq!(next(&mut host).await["id"], "send-a");
    says(
        &host,
        &mut actor,
        1,
        "accepted",
        r#"{"instruction":"send-a"}"#,
    )
    .await;
    says(
        &host,
        &mut actor,
        2,
        "turnStarted",
        r#"{"turn":"new","by":"user","quiet":false}"#,
    )
    .await;
    says(
        &host,
        &mut actor,
        3,
        "turnEnded",
        r#"{"turn":"new","end":{"type":"completed"}}"#,
    )
    .await;
    let waiting = queue(&f, "a").await;
    assert_eq!(waiting.paused, Some(PauseReason::Interrupted));
    assert!(
        waiting
            .items
            .iter()
            .all(|item| item.state == InstructionState::Queued)
    );
    actor
        .asked(Ask::change(
            resume(),
            Default::default(),
            f.svc.paths.clone(),
        ))
        .await
        .expect("continue");
    assert_eq!(next(&mut host).await["id"], "typed");
}

#[tokio::test]
async fn an_unscoped_request_is_refused_even_if_a_turn_ends_beside_it() {
    for turn in [false, true] {
        let (f, mut actor, mut host) = live().await;
        if turn {
            f.apply("a", vec![started("first")]).await;
        }
        let body = json!({"kind":"request","id":"r","ask":{"type":"permission","action":"command","subject":"build"},
            "answers":["allowOnce","refuse"],"complete":true,"state":{"type":"open"}});
        let item = json!({"key":"r","turn":null,"open":true,"body":body});
        says(&host, &mut actor, 1, "item", &item.to_string()).await;
        mark(&f).await;
        halt(&mut actor).await;
        if turn {
            says(
                &host,
                &mut actor,
                2,
                "turnEnded",
                r#"{"turn":"first","end":{"type":"interrupted"}}"#,
            )
            .await;
        }
        let answer = ChatAnswer::Choice {
            choice: ChatChoice::Refuse,
        };
        assert_eq!(
            request(&f, "a", "r").await.1.state,
            RequestState::Answering {
                answer: answer.clone()
            }
        );
        let mut commands = vec![next(&mut host).await];
        if turn {
            commands.push(next(&mut host).await);
        }
        assert!(commands.contains(&json!({"type":"answer","request":"r","answer":answer})));
        says(
            &host,
            &mut actor,
            if turn { 3 } else { 2 },
            "requestClosed",
            r#"{"request":"r"}"#,
        )
        .await;
        assert_eq!(
            request(&f, "a", "r").await.1.state,
            RequestState::Answered { answer }
        );
        assert!(
            !f.write("a", |tx, _, _| crate::delegation::stop::pending(tx, "a"))
                .await
        );
        send_now(&mut actor, send("a")).await;
        assert_eq!(next(&mut host).await["id"], "send-a");
    }
}

#[tokio::test]
async fn a_direct_child_stop_closes_a_request_without_a_safe_answer() {
    let (f, mut actor, _host) = live().await;
    f.apply("a", vec![approval("r", None, "work")]).await;
    everything(&mut actor, 1).await.expect("stop");
    assert_eq!(request(&f, "a", "r").await.1.state, RequestState::Gone);
    assert_eq!(f.row("a").await.record.sent_write, 0);
    send_now(&mut actor, send("a")).await;
}

#[tokio::test]
async fn a_confirmed_unwritten_stop_is_retried_only_once_for_its_turn() {
    use super::link::Replay;
    let (f, mut actor, mut host) = live().await;
    f.apply("a", vec![started("first")]).await;
    everything(&mut actor, 1).await.expect("interrupt");
    assert_eq!(next(&mut host).await["turn"], "first");
    // Present the adapter with the greeting of a host missing the last write.
    for sent in [1, 2] {
        let link = actor.link.as_mut().expect("connected");
        link.replay = Some(Replay {
            next_seq: 1,
            last_write: sent - 1,
            sent,
            held: vec![],
        });
        actor.caught_up().await;
        let record = f.row("a").await.record;
        assert_eq!(record.sent_write, 2);
        assert_eq!(record.interrupting, sent == 1);
        if sent == 1 {
            assert_eq!(next(&mut host).await["turn"], "first");
        }
    }
}

#[tokio::test]
async fn an_undeliverable_refusal_closes_the_child_request() {
    let (f, mut actor, mut host) = live().await;
    let body = json!({"kind":"request","id":"r","ask":{"type":"permission","action":"command","subject":"build"},
        "answers":["refuseAndStop"],"complete":true,"state":{"type":"open"}});
    let item = json!({"key":"r","turn":null,"open":true,"body":body});
    says(&host, &mut actor, 1, "item", &item.to_string()).await;
    everything(&mut actor, 1).await.expect("stop");
    assert_eq!(f.row("a").await.record.sent_write, 1);
    assert_eq!(next(&mut host).await["answer"]["choice"], "refuseAndStop");
    says(&host, &mut actor, 2, "answerFailed", r#"{"request":"r"}"#).await;
    assert_eq!(request(&f, "a", "r").await.1.state, RequestState::Gone);
    assert_eq!(f.row("a").await.record.sent_write, 1);
    assert!(
        !f.write("a", |tx, _, _| crate::delegation::stop::pending(tx, "a"))
            .await
    );
}

#[tokio::test]
async fn a_detached_card_uses_only_an_unambiguous_refusal() {
    let (f, mut actor, mut host) = live().await;
    f.apply(
        "a",
        vec![started("first"), approval("r", Some("first"), "work")],
    )
    .await;
    mark(&f).await;
    halt(&mut actor).await;
    assert_eq!(next(&mut host).await["type"], "interrupt");
    let options = json!([{"value":"yes","label":"yes","refuses":false},
                         {"value":"no","label":"no","refuses":true}]);
    let body = json!({"kind":"request","id":"r","ask":{"type":"permission","action":"command","subject":"build"},
        "options":options,"complete":true,"state":{"type":"open"}});
    let item = json!({"key":"r","turn":null,"open":true,"body":body});
    says(&host, &mut actor, 1, "item", &item.to_string()).await;
    assert_eq!(f.row("a").await.record.sent_write, 2);
    let answer = next(&mut host).await;
    assert_eq!(
        answer["answer"]["fields"],
        json!([{"name":"option","values":["no"]}])
    );
    let mut ambiguous = item;
    ambiguous["key"] = json!("s");
    ambiguous["body"]["id"] = json!("s");
    ambiguous["body"]["options"][0]["value"] = json!("no");
    says(&host, &mut actor, 2, "item", &ambiguous.to_string()).await;
    assert_eq!(request(&f, "a", "s").await.1.state, RequestState::Gone);
    assert_eq!(f.row("a").await.record.sent_write, 2);
}
