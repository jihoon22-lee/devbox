//! What an answer and a stop do to the stored conversation, and what the tool's events do to them.

use super::apply::Change;
use super::apply_fixture::*;
use super::model::*;
use super::queue::{decide, mark_sending};
use super::requests::{interrupt, respond};
use super::submit::{Refusal, submit};
use super::test_fixture::Fixture;
use crate::{model::AgentsError, state::AgentState};
use devbox_harness::{
    adapter::{ChatContent, ChatFeatures, ChatWork, Command, Event, FailReason, TurnEnd},
    model::{
        ChatAnswer, ChatAsk, ChatChoice, ChatField, ChatItemBody, ChatRequest, FieldAnswer,
        FieldKind, NoticeCode, PermissionAction, RequestState,
    },
};

const FEATURES: ChatFeatures = ChatFeatures {
    steer: true,
    compact: true,
    slash_text: true,
    work: true,
};

type Said = Result<Option<Command>, AgentsError>;

fn said_as(result: Result<Option<Command>, Refusal>) -> rusqlite::Result<Said> {
    match result {
        Ok(command) => Ok(Ok(command)),
        Err(Refusal::Domain(error)) => Ok(Err(error)),
        Err(Refusal::Sql(error)) => Err(error),
    }
}

fn choice(choice: ChatChoice) -> ChatAnswer {
    ChatAnswer::Choice { choice }
}

async fn request(f: &Fixture, id: &str, key: &str) -> (TimelineItem, ChatRequest) {
    let items = f.items(id).await;
    let item = items
        .into_iter()
        .find(|item| matches!(&item.body, ChatItemBody::Request(request) if request.id == key))
        .expect("request item");
    let ChatItemBody::Request(request) = item.body.clone() else {
        unreachable!()
    };
    (item, request)
}

/// Answers `key` with the confirm value the card shows now.
async fn answer(f: &Fixture, id: &str, key: &str, answer: ChatAnswer) -> Said {
    let (_, request) = request(f, id, key).await;
    answer_shown(f, id, key, &request.shown(), answer).await
}

async fn answer_shown(f: &Fixture, id: &str, key: &str, shown: &str, answer: ChatAnswer) -> Said {
    let p = RespondRequest {
        id: id.into(),
        generation: 1,
        request: key.into(),
        shown: shown.into(),
        answer,
    };
    f.write(id, move |tx, chat, task| {
        let said = said_as(respond(tx, chat, &p, true))?;
        super::apply::apply(tx, chat, task, vec![]).expect("settle");
        Ok(said)
    })
    .await
}

async fn stop(f: &Fixture, id: &str, what: InterruptWhat) -> Said {
    let p = InterruptChat {
        id: id.into(),
        generation: 1,
        what,
    };
    f.write(id, move |tx, chat, task| {
        let said = said_as(interrupt(tx, chat, &p, true))?;
        super::apply::apply(tx, chat, task, vec![]).expect("settle");
        Ok(said)
    })
    .await
}

fn turn(turn: &str) -> InterruptWhat {
    InterruptWhat::Turn { turn: turn.into() }
}

async fn asked(f: &Fixture, id: &str, request: &str, how: SubmitHow) -> Result<(), AgentsError> {
    let p = SubmitInstruction {
        id: id.into(),
        request_id: request.into(),
        generation: 1,
        content: ChatContent::Text {
            text: request.into(),
        },
        how,
    };
    f.write(id, move |tx, chat, task| {
        Ok(said_as(submit(tx, chat, task, &p, FEATURES, true))?.map(|_| ()))
    })
    .await
}

/// An open turn `t1` with the approval `r`.
async fn waiting(f: &Fixture, id: &str) {
    f.running(id).await;
    f.apply(id, vec![started("t1"), approval("r", Some("t1"), "rm x")])
        .await;
}

#[tokio::test]
async fn an_answer_moves_its_request() {
    let f = Fixture::new();
    let answering = RequestState::Answering {
        answer: choice(ChatChoice::Refuse),
    };
    let answered = RequestState::Answered {
        answer: choice(ChatChoice::Refuse),
    };
    let cases = [
        ("closed", closed_request("r"), answered.clone()),
        ("ended", completed("t1"), answered.clone()),
        ("over", over(false), RequestState::Gone),
        (
            "failed",
            event(Event::AnswerFailed {
                request: "r".into(),
            }),
            RequestState::Open,
        ),
        // Told again it keeps what was answered.
        (
            "again",
            approval("r", Some("t1"), "rm y"),
            answering.clone(),
        ),
    ];
    for (id, change, after) in cases {
        waiting(&f, id).await;
        let said = answer(&f, id, "r", choice(ChatChoice::Refuse)).await;
        assert!(matches!(said, Ok(Some(Command::Answer { .. }))), "{id}");
        assert_eq!(request(&f, id, "r").await.1.state, answering, "{id}");
        assert_eq!(f.task(id).await.state, AgentState::Running, "{id}");
        f.apply(id, vec![change]).await;
        assert_eq!(request(&f, id, "r").await.1.state, after, "{id}");
    }
    // Without an answer the end of its turn voids it.
    waiting(&f, "open").await;
    f.apply("open", vec![completed("t1")]).await;
    assert_eq!(request(&f, "open", "r").await.1.state, RequestState::Gone);
}

#[tokio::test]
async fn only_an_open_request_is_shown_with_its_confirm_value() {
    let f = Fixture::new();
    waiting(&f, "a").await;
    let (item, card) = request(&f, "a", "r").await;
    assert_eq!(item.shown, Some(card.shown()));
    answer(&f, "a", "r", choice(ChatChoice::Refuse))
        .await
        .expect("answered");
    assert_eq!(request(&f, "a", "r").await.0.shown, None);
}

#[tokio::test]
async fn an_answer_is_checked_in_order() {
    let f = Fixture::new();
    waiting(&f, "a").await;
    let shown = request(&f, "a", "r").await.1.shown();
    let allow = choice(ChatChoice::AllowOnce);
    let said = answer_shown(&f, "a", "other", &shown, allow.clone()).await;
    assert_eq!(said, Err(AgentsError::RequestClosed {}));
    let said = answer_shown(&f, "a", "r", "stale", allow.clone()).await;
    assert_eq!(said, Err(AgentsError::RequestChanged {}));
    // `approval` offers nothing but what may always be given.
    let said = answer_shown(&f, "a", "r", &shown, allow.clone()).await;
    let field = "choice".into();
    assert_eq!(said, Err(AgentsError::AnswerInvalid { field }));
    assert_eq!(request(&f, "a", "r").await.1.state, RequestState::Open);
    let refuse = choice(ChatChoice::Refuse);
    answer_shown(&f, "a", "r", &shown, refuse.clone())
        .await
        .expect("refused");
    // The same again is not sent again; another is too late.
    let said = answer_shown(&f, "a", "r", &shown, refuse).await;
    assert_eq!(said, Ok(None));
    let said = answer_shown(&f, "a", "r", &shown, allow).await;
    assert_eq!(said, Err(AgentsError::RequestClosed {}));
}

#[tokio::test]
async fn a_secret_goes_to_the_tool_and_is_not_stored() {
    let f = Fixture::new();
    f.running("a").await;
    let field = |name: &str, secret| ChatField {
        name: name.into(),
        kind: FieldKind::Text,
        secret,
        ..Default::default()
    };
    let card = ChatRequest {
        id: "r".into(),
        ask: ChatAsk::Question {
            asker: None,
            text: "?".into(),
            fields: vec![field("name", false), field("token", true)],
        },
        complete: true,
        state: RequestState::Open,
        ..Default::default()
    };
    f.apply(
        "a",
        vec![item("r", None, true, ChatItemBody::Request(card))],
    )
    .await;
    let filled = |token: &str| ChatAnswer::Fields {
        fields: [("name", "kim"), ("token", token)]
            .map(|(name, value)| FieldAnswer {
                name: name.into(),
                values: vec![value.into()],
            })
            .into(),
    };
    let said = answer(&f, "a", "r", filled("s3cret")).await;
    let sent = Command::Answer {
        request: "r".into(),
        answer: filled("s3cret"),
    };
    assert_eq!(said, Ok(Some(sent)));
    let kept = RequestState::Answering { answer: filled("") };
    assert_eq!(request(&f, "a", "r").await.1.state, kept);
    assert!(f.dump("a").await.iter().all(|row| !row.contains("s3cret")));
    let shown = "any";
    let said = answer_shown(&f, "a", "r", shown, filled("s3cret")).await;
    assert_eq!(said, Ok(None));
}

#[tokio::test]
async fn an_answer_that_did_not_arrive_asks_again() {
    let f = Fixture::new();
    waiting(&f, "a").await;
    let before = f.task("a").await.attention.expect("asked").seq;
    answer(&f, "a", "r", choice(ChatChoice::Refuse))
        .await
        .expect("answered");
    assert_eq!(f.task("a").await.attention, None);
    let failed = Event::AnswerFailed {
        request: "r".into(),
    };
    f.apply("a", vec![event(failed)]).await;
    let task = f.task("a").await;
    assert_eq!(task.state, AgentState::Waiting);
    let alert = task.attention.expect("asked again");
    assert_eq!(alert.kind, "input");
    assert_eq!(alert.request, Some(request(&f, "a", "r").await.0.position));
    assert_ne!(alert.seq, before);
}

#[tokio::test]
async fn a_stop_is_sent_once_and_waits_for_the_end() {
    let f = Fixture::new();
    waiting(&f, "a").await;
    asked(&f, "a", "q", SubmitHow::Queue).await.expect("queued");
    let said = stop(&f, "a", turn("other")).await;
    assert_eq!(said, Err(AgentsError::TurnOver {}));
    let said = stop(&f, "a", turn("t1")).await;
    let sent = Command::Interrupt { turn: "t1".into() };
    assert_eq!(said, Ok(Some(sent)));
    let record = f.row("a").await.record;
    assert!(record.stopping.is_some());
    assert_eq!(record.paused, Some(PauseReason::Interrupted));
    assert_eq!(stop(&f, "a", turn("t1")).await, Ok(None));
    let steer = SubmitHow::Steer { turn: "t1".into() };
    let said = asked(&f, "a", "s", steer).await;
    assert_eq!(said, Err(AgentsError::TurnOver {}));
    f.apply("a", vec![ended("t1", TurnEnd::Interrupted)]).await;
    assert_eq!(f.row("a").await.record.stopping, None);
}

#[tokio::test]
async fn a_reservation_made_during_a_stop_waits() {
    let f = Fixture::new();
    let failed = TurnEnd::Failed {
        reason: FailReason::Other,
        message: "x".into(),
    };
    for (id, end) in [("done", TurnEnd::Completed), ("failed", failed)] {
        waiting(&f, id).await;
        stop(&f, id, turn("t1")).await.expect("stop");
        assert_eq!(f.row(id).await.record.paused, None, "{id}");
        let a = format!("{id}-a");
        asked(&f, id, &a, SubmitHow::Queue).await.expect("queued");
        f.apply(id, vec![ended("t1", end)]).await;
        let paused = f.row(id).await.record.paused;
        assert_eq!(paused, Some(PauseReason::Interrupted), "{id}");
        let next = f
            .write(id, |tx, chat, task| {
                let Some(mut row) = decide(tx, chat, task)?.1 else {
                    return Ok(None);
                };
                mark_sending(tx, chat, &mut row)?;
                Ok(Some(row.id))
            })
            .await;
        assert_eq!(next, None, "{id}");
    }
}

#[tokio::test]
async fn a_failed_stop_is_told_unless_the_turn_is_over() {
    let f = Fixture::new();
    let failed = || event(Event::InterruptFailed { turn: "t1".into() });
    for (id, ended_first) in [("open", false), ("over", true)] {
        waiting(&f, id).await;
        stop(&f, id, turn("t1")).await.expect("stop");
        let mut changes = vec![failed()];
        if ended_first {
            changes.insert(0, completed("t1"));
        }
        f.apply(id, changes).await;
        assert_eq!(f.row(id).await.record.stopping, None, "{id}");
        let told = f.items(id).await.iter().any(|item| {
            matches!(&item.body, ChatItemBody::Notice { code, .. } if *code == NoticeCode::InterruptFailed)
        });
        assert_eq!(told, !ended_first, "{id}");
    }
}

#[tokio::test]
async fn background_work_is_replaced_bounded_and_ended_by_name() {
    let f = Fixture::new();
    f.running("a").await;
    let work = |count: usize| {
        let all = (0..count)
            .map(|n| ChatWork {
                id: format!("w{n}"),
                command: "sleep".into(),
                turn: None,
                process: true,
            })
            .collect();
        event(Event::Work(Some(all)))
    };
    f.apply("a", vec![work(201)]).await;
    let kept = f.row("a").await.record.work.expect("work");
    assert_eq!(kept.len(), 200);
    let end = |work: &str| InterruptWhat::Work { work: work.into() };
    let said = stop(&f, "a", end("w1")).await;
    assert_eq!(said, Ok(Some(Command::EndWork { work: "w1".into() })));
    assert_eq!(stop(&f, "a", end("w200")).await, Ok(None));
    f.apply("a", vec![work(1)]).await;
    assert_eq!(f.row("a").await.record.work.expect("work").len(), 1);
    f.apply("a", vec![over(true)]).await;
    assert_eq!(f.row("a").await.record.work, None);
}

/// An approval whose card offers [거절하고 중단].
fn stoppable(id: &str, turn: Option<&str>) -> Change {
    let card = ChatRequest {
        id: id.into(),
        ask: ChatAsk::Permission {
            action: PermissionAction::Command,
            subject: "rm x".into(),
            folder: None,
            files: vec![],
            reason: None,
        },
        answers: vec![
            ChatChoice::AllowOnce,
            ChatChoice::Refuse,
            ChatChoice::RefuseAndStop,
        ],
        complete: true,
        state: RequestState::Open,
        ..Default::default()
    };
    item(id, turn, true, ChatItemBody::Request(card))
}

#[tokio::test]
async fn refusing_and_stopping_is_a_stop() {
    let f = Fixture::new();
    f.running("a").await;
    let both = vec![
        started("t1"),
        stoppable("r", Some("t1")),
        stoppable("s", Some("t1")),
    ];
    f.apply("a", both).await;
    answer(&f, "a", "r", choice(ChatChoice::RefuseAndStop))
        .await
        .expect("answered");
    assert!(f.row("a").await.record.stopping.is_some());
    let said = answer(&f, "a", "s", choice(ChatChoice::AllowOnce)).await;
    assert_eq!(said, Err(AgentsError::RequestClosed {}));
    assert_eq!(request(&f, "a", "s").await.1.state, RequestState::Open);
    // Reserved after it, and the tool tells another end.
    asked(&f, "a", "q", SubmitHow::Queue).await.expect("queued");
    f.apply("a", vec![completed("t1")]).await;
    let record = f.row("a").await.record;
    assert_eq!(record.stopping, None);
    assert_eq!(record.paused, Some(PauseReason::Interrupted));
}

#[tokio::test]
async fn refusing_and_stopping_without_a_turn_holds_what_is_reserved() {
    let f = Fixture::new();
    for (id, reserved) in [("empty", false), ("full", true)] {
        f.running(id).await;
        f.apply(id, vec![stoppable("r", None)]).await;
        if reserved {
            let a = format!("{id}-a");
            asked(&f, id, &a, SubmitHow::Queue).await.expect("queued");
        }
        answer(&f, id, "r", choice(ChatChoice::RefuseAndStop))
            .await
            .expect("answered");
        let record = f.row(id).await.record;
        assert_eq!(record.stopping, None, "{id}");
        let expected = reserved.then_some(PauseReason::Interrupted);
        assert_eq!(record.paused, expected, "{id}");
    }
}

#[tokio::test]
async fn refusing_stops_only_where_the_card_offers_it() {
    let f = Fixture::new();
    // `approval` offers nothing: the tool declines and goes on, so nothing waits for an end.
    waiting(&f, "a").await;
    answer(&f, "a", "r", choice(ChatChoice::RefuseAndStop))
        .await
        .expect("answered");
    assert_eq!(f.row("a").await.record.stopping, None);
}

#[tokio::test]
async fn a_stop_answer_that_did_not_arrive_is_no_stop() {
    let f = Fixture::new();
    f.running("a").await;
    f.apply("a", vec![started("t1"), stoppable("r", Some("t1"))])
        .await;
    answer(&f, "a", "r", choice(ChatChoice::RefuseAndStop))
        .await
        .expect("answered");
    let failed = Event::AnswerFailed {
        request: "r".into(),
    };
    f.apply("a", vec![event(failed)]).await;
    assert_eq!(f.row("a").await.record.stopping, None);
    let said = answer(&f, "a", "r", choice(ChatChoice::AllowOnce)).await;
    assert!(matches!(said, Ok(Some(Command::Answer { .. }))), "{said:?}");
}

#[tokio::test]
async fn a_new_turn_ends_a_pending_stop() {
    let f = Fixture::new();
    waiting(&f, "a").await;
    stop(&f, "a", turn("t1")).await.expect("stop");
    asked(&f, "a", "q", SubmitHow::Queue).await.expect("queued");
    f.write("a", |_, chat, _| {
        chat.record.paused = None;
        Ok(())
    })
    .await;
    f.apply("a", vec![started("t2")]).await;
    let record = f.row("a").await.record;
    assert_eq!(record.stopping, None);
    assert_eq!(record.paused, Some(PauseReason::Interrupted));
}

#[tokio::test]
async fn a_closed_request_told_again_is_left_as_it_was() {
    let f = Fixture::new();
    waiting(&f, "a").await;
    answer(&f, "a", "r", choice(ChatChoice::Refuse))
        .await
        .expect("answered");
    f.apply("a", vec![closed_request("r")]).await;
    let before = request(&f, "a", "r").await;
    f.apply("a", vec![approval("r", Some("t1"), "rm y")]).await;
    let after = request(&f, "a", "r").await;
    assert_eq!(after.1, before.1);
    assert!(!after.0.open);
}

#[tokio::test]
async fn background_work_keeps_bounded_names_and_commands() {
    let f = Fixture::new();
    f.running("a").await;
    let work = |id: String, command: String| ChatWork {
        id,
        command,
        turn: None,
        process: true,
    };
    let told = vec![
        work("w".repeat(257), "sleep".into()),
        work("w".into(), "가".repeat(10_000)),
    ];
    f.apply("a", vec![event(Event::Work(Some(told)))]).await;
    let kept = f.row("a").await.record.work.expect("work");
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].id, "w");
    assert_eq!(kept[0].command, "가".repeat(1365));
}

#[tokio::test]
async fn an_interrupt_still_goes_out_after_a_stop_answer() {
    let f = Fixture::new();
    f.running("a").await;
    f.apply("a", vec![started("t1"), stoppable("r", Some("t1"))])
        .await;
    answer(&f, "a", "r", choice(ChatChoice::RefuseAndStop))
        .await
        .expect("answered");
    // The tool closed the request and goes on.
    f.apply("a", vec![closed_request("r")]).await;
    let sent = Command::Interrupt { turn: "t1".into() };
    assert_eq!(stop(&f, "a", turn("t1")).await, Ok(Some(sent)));
    assert_eq!(stop(&f, "a", turn("t1")).await, Ok(None));
}

#[tokio::test]
async fn a_stop_answer_that_did_not_arrive_takes_back_only_its_own_stop() {
    let f = Fixture::new();
    let failed = |key: &str| {
        event(Event::AnswerFailed {
            request: key.into(),
        })
    };
    let refused_and_stopped = async |id: &str, keys: &[&str]| {
        for key in keys {
            answer(&f, id, key, choice(ChatChoice::RefuseAndStop))
                .await
                .expect("answered");
        }
    };
    for id in ["interrupt", "card"] {
        f.running(id).await;
        let both = vec![
            started("t1"),
            stoppable("r", Some("t1")),
            stoppable("s", Some("t1")),
        ];
        f.apply(id, both).await;
    }
    stop(&f, "interrupt", turn("t1")).await.expect("stop");
    refused_and_stopped("interrupt", &["r"]).await;
    f.apply("interrupt", vec![failed("r")]).await;
    assert!(f.row("interrupt").await.record.stopping.is_some());

    refused_and_stopped("card", &["r", "s"]).await;
    f.apply("card", vec![closed_request("r"), failed("s")])
        .await;
    assert!(f.row("card").await.record.stopping.is_some());
    let said = answer(&f, "card", "s", choice(ChatChoice::AllowOnce)).await;
    assert_eq!(said, Err(AgentsError::RequestClosed {}));
}

#[tokio::test]
async fn a_failed_interrupt_leaves_the_stop_of_an_answer() {
    let f = Fixture::new();
    f.running("a").await;
    f.apply("a", vec![started("t1"), stoppable("r", Some("t1"))])
        .await;
    answer(&f, "a", "r", choice(ChatChoice::RefuseAndStop))
        .await
        .expect("answered");
    stop(&f, "a", turn("t1")).await.expect("stop");
    let failed = Event::InterruptFailed { turn: "t1".into() };
    f.apply("a", vec![event(failed)]).await;
    assert!(f.row("a").await.record.stopping.is_some());
    // It did not reach the tool, so it can be sent again.
    let sent = Command::Interrupt { turn: "t1".into() };
    assert_eq!(stop(&f, "a", turn("t1")).await, Ok(Some(sent)));
}
