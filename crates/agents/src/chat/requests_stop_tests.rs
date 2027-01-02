//! What stopping a turn does to what is answered, reserved and sent next.

use super::apply::Change;
use super::apply_fixture::*;
use super::model::*;
use super::queue::{Decided, decide, mark_sending};
use super::requests_tests::*;
use super::test_fixture::Fixture;
use crate::model::AgentsError;
use devbox_harness::{
    adapter::{Command, Event, FailReason, TurnEnd},
    model::{
        ChatAnswer, ChatAsk, ChatChoice, ChatItemBody, ChatRequest, FieldAnswer, NoticeCode,
        OPTION, PermissionAction, RequestState, ToolOption,
    },
};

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
    f.apply("a", vec![started("t2")]).await;
    let sent = Command::Interrupt { turn: "t2".into() };
    assert_eq!(stop(&f, "a", turn("t2")).await, Ok(Some(sent)));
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
                let Decided::Send(mut row) = decide(tx, chat, task, false)? else {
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
    item(id, turn, true, ChatItemBody::Request(Box::new(card)))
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
async fn a_refusal_in_the_tools_own_words_still_goes_out_during_a_stop() {
    let f = Fixture::new();
    f.running("a").await;
    let own = |value: &str, refuses| ToolOption {
        value: value.into(),
        label: value.into(),
        refuses,
    };
    let card = ChatRequest {
        id: "r".into(),
        ask: ChatAsk::Permission {
            action: PermissionAction::Command,
            subject: "ls".into(),
            folder: None,
            reason: None,
            files: vec![],
        },
        answers: vec![ChatChoice::Refuse],
        options: vec![own("yes", false), own("no", true)],
        complete: true,
        state: RequestState::Open,
        ..Default::default()
    };
    let card = item("r", Some("t1"), true, ChatItemBody::Request(Box::new(card)));
    f.apply("a", vec![started("t1"), card]).await;
    stop(&f, "a", turn("t1")).await.expect("stop");
    let pick = |value: &str| ChatAnswer::Fields {
        fields: vec![FieldAnswer {
            name: OPTION.into(),
            values: vec![value.into()],
        }],
    };
    let said = answer(&f, "a", "r", pick("yes")).await;
    assert_eq!(said, Err(AgentsError::RequestClosed {}));
    let sent = Command::Answer {
        request: "r".into(),
        answer: pick("no"),
    };
    assert_eq!(answer(&f, "a", "r", pick("no")).await, Ok(Some(sent)));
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

#[tokio::test]
async fn refusing_and_stopping_outside_the_open_turn_holds_what_is_reserved() {
    let f = Fixture::new();
    f.running("a").await;
    // Its own turn is over by the record, and another one is open.
    f.apply("a", vec![started("t2"), stoppable("r", Some("t1"))])
        .await;
    asked(&f, "a", "q", SubmitHow::Queue).await.expect("queued");
    answer(&f, "a", "r", choice(ChatChoice::RefuseAndStop))
        .await
        .expect("answered");
    let record = f.row("a").await.record;
    assert_eq!(record.stopping, None);
    assert_eq!(record.paused, Some(PauseReason::Interrupted));
}

#[tokio::test]
async fn an_interrupt_after_a_stop_answer_takes_the_time_anew() {
    let f = Fixture::new();
    f.running("a").await;
    f.apply("a", vec![started("t1"), stoppable("r", Some("t1"))])
        .await;
    answer(&f, "a", "r", choice(ChatChoice::RefuseAndStop))
        .await
        .expect("answered");
    f.write("a", |_, chat, _| {
        chat.record.stopping = Some(1);
        Ok(())
    })
    .await;
    stop(&f, "a", turn("t1")).await.expect("stop");
    assert!(f.row("a").await.record.stopping > Some(1));
}

#[tokio::test]
async fn nothing_without_a_turn_is_allowed_while_a_stop_is_out() {
    let f = Fixture::new();
    let interrupt_failed = event(Event::InterruptFailed { turn: "t1".into() });
    let over = ended("t1", TurnEnd::Completed);
    for (id, after) in [("failed", interrupt_failed), ("ended", over)] {
        f.running(id).await;
        let asked = vec![
            started("t1"),
            stoppable("sub", None),
            stoppable("other", None),
        ];
        f.apply(id, asked).await;
        stop(&f, id, turn("t1")).await.expect("stop");
        let said = answer(&f, id, "sub", choice(ChatChoice::AllowOnce)).await;
        assert_eq!(said, Err(AgentsError::RequestClosed {}), "{id}");
        assert_eq!(request(&f, id, "sub").await.1.state, RequestState::Open);
        let said = answer(&f, id, "other", choice(ChatChoice::Refuse)).await;
        assert!(matches!(said, Ok(Some(_))), "{id} {said:?}");
        f.apply(id, vec![after]).await;
        let said = answer(&f, id, "sub", choice(ChatChoice::AllowOnce)).await;
        assert!(matches!(said, Ok(Some(_))), "{id} {said:?}");
    }
}

#[tokio::test]
async fn what_comes_back_after_a_stop_without_an_end_is_not_told() {
    let f = Fixture::new();
    f.running("a").await;
    f.apply("a", vec![started("t1")]).await;
    let steer = SubmitHow::Steer { turn: "t1".into() };
    asked(&f, "a", "s", steer).await.expect("steered");
    stop(&f, "a", turn("t1")).await.expect("stop");
    // `t1` ends without a sign, and the next turn shows it.
    f.apply("a", vec![started("t2"), completed("t2")]).await;
    let told = f.task("a").await.attention;
    let back = event(Event::Returned {
        instruction: "s".into(),
    });
    f.apply("a", vec![back]).await;
    assert_eq!(f.instruction("s").await.state, InstructionState::Queued);
    assert_eq!(f.task("a").await.attention, told);
}

#[tokio::test]
async fn a_failed_card_stop_preserves_a_separate_interrupt_and_another_card_stop() {
    let f = Fixture::new();
    f.running("a").await;
    f.apply(
        "a",
        vec![
            started("t1"),
            stoppable("r", Some("t1")),
            stoppable("s", Some("t1")),
        ],
    )
    .await;
    for key in ["r", "s"] {
        answer(&f, "a", key, choice(ChatChoice::RefuseAndStop))
            .await
            .expect("answered");
    }
    stop(&f, "a", turn("t1")).await.expect("interrupt");
    f.apply(
        "a",
        vec![
            closed_request("r"),
            event(Event::CardStopFailed {
                turn: "t1".into(),
                request: "r".into(),
            }),
        ],
    )
    .await;
    let record = f.row("a").await.record;
    assert_eq!(record.stop_answers, ["s"]);
    assert!(record.interrupting && record.stopping.is_some());
}
