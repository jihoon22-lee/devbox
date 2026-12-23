//! That the contract check catches a broken promise.

use super::{Broken, check_contract};
use crate::adapter::*;
use crate::model::*;

fn content() -> ChatContent {
    ChatContent::Text { text: "hi".into() }
}

fn instruct(id: &str) -> Input<'static> {
    let settings = ChosenSettings::default();
    Input::Do(Command::Instruct {
        id: id.into(),
        content: content(),
        settings,
    })
}

fn gives(events: Vec<Event>) -> Step {
    Step {
        events,
        ..Step::default()
    }
}

fn line(events: Vec<Event>) -> (Input<'static>, Step) {
    (
        Input::Line {
            stream: Stream::Out,
            bytes: b"",
        },
        gives(events),
    )
}

fn opened() -> Vec<(Input<'static>, Step)> {
    let event = Event::Opened {
        conversation: "c".into(),
        version: None,
        replaced: false,
    };
    vec![(Input::Started, Step::default()), line(vec![event])]
}

fn accepted() -> Event {
    Event::Accepted {
        instruction: "i".into(),
    }
}

fn started(by: TurnBy) -> Event {
    Event::TurnStarted {
        turn: "t".into(),
        by,
        quiet: false,
    }
}

fn ended(end: TurnEnd) -> Event {
    Event::TurnEnded {
        turn: "t".into(),
        end,
    }
}

fn item(key: &str, open: bool, body: ChatItemBody) -> Event {
    Event::Item(ItemUpdate {
        key: key.into(),
        turn: Some("t".into()),
        open,
        body,
    })
}

fn answer() -> Event {
    item(
        "a",
        false,
        ChatItemBody::Answer {
            text: "a".into(),
            questions: Vec::new(),
        },
    )
}

fn request() -> Event {
    let request = ChatRequest {
        id: "r".into(),
        state: RequestState::Open,
        ..ChatRequest::default()
    };
    item("r", true, ChatItemBody::Request(request))
}

fn answer_request() -> Input<'static> {
    let answer = ChatAnswer::Choice {
        choice: ChatChoice::Refuse,
    };
    Input::Do(Command::Answer {
        request: "r".into(),
        answer,
    })
}

fn after_open(steps: Vec<(Input<'static>, Step)>) -> Vec<(Input<'static>, Step)> {
    let mut trace = opened();
    trace.extend(steps);
    trace
}

#[test]
fn a_kept_contract_passes() {
    let done = ended(TurnEnd::Completed);
    let trace = after_open(vec![
        (instruct("i"), Step::default()),
        line(vec![accepted(), started(TurnBy::User), request()]),
        (answer_request(), Step::default()),
        line(vec![
            Event::RequestClosed {
                request: "r".into(),
            },
            answer(),
            done,
        ]),
        line(vec![started(TurnBy::Tool), ended(TurnEnd::Quiet)]),
        (
            Input::Ended {
                code: Some(0),
                signal: None,
            },
            Step::default(),
        ),
    ]);
    assert_eq!(check_contract(&trace), Ok(()));
}

#[test]
fn an_instruction_given_during_a_turn_is_not_counted() {
    let turn = |turn: &str| Event::TurnStarted {
        turn: turn.into(),
        by: TurnBy::User,
        quiet: false,
    };
    let end = |turn: &str| Event::TurnEnded {
        turn: turn.into(),
        end: TurnEnd::Completed,
    };
    let finished = Event::Finished {
        instruction: "i".into(),
    };
    for after in [
        vec![accepted(), turn("u"), end("u")],
        vec![turn("u"), accepted(), end("u")],
        vec![accepted(), finished],
    ] {
        let trace = after_open(vec![
            line(vec![started(TurnBy::Tool)]),
            (instruct("i"), Step::default()),
            line(vec![ended(TurnEnd::Completed)]),
            line(after),
        ]);
        assert_eq!(check_contract(&trace), Ok(()));
    }
}

#[test]
fn each_broken_promise_is_caught_at_its_step() {
    let done = || ended(TurnEnd::Completed);
    let user = || started(TurnBy::User);
    let asked = |events| after_open(vec![(instruct("i"), Step::default()), line(events)]);
    let cases = [
        // A turn that never ends.
        (asked(vec![accepted(), user()]), 3, "every turn ends"),
        // Accepted later than the answer.
        (
            asked(vec![user(), answer(), accepted(), done()]),
            3,
            "Accepted comes before the first item of the answer",
        ),
        // Accepted and no turn.
        (
            asked(vec![accepted()]),
            3,
            "an accepted instruction has a turn or Finished",
        ),
        (
            asked(vec![
                accepted(),
                user(),
                done(),
                Event::Returned {
                    instruction: "i".into(),
                },
            ]),
            3,
            "an instruction ends only once",
        ),
        (
            after_open(vec![(
                Input::Ended {
                    code: None,
                    signal: None,
                },
                gives(vec![answer()]),
            )]),
            2,
            "Ended after Opened has no events",
        ),
        (
            after_open(vec![line(vec![
                started(TurnBy::Tool),
                request(),
                ended(TurnEnd::Quiet),
            ])]),
            2,
            "no Quiet over an open request or item",
        ),
        (
            after_open(vec![
                line(vec![request()]),
                (answer_request(), Step::default()),
            ]),
            3,
            "every Answer finishes",
        ),
        // A turn the tool started earlier does not excuse a later answer.
        (
            after_open(vec![
                line(vec![started(TurnBy::Tool), done()]),
                (instruct("i"), Step::default()),
                line(vec![answer(), user(), accepted(), done()]),
            ]),
            4,
            "Accepted comes before the first item of the answer",
        ),
    ];
    for (trace, step, rule) in cases {
        assert_eq!(check_contract(&trace), Err(Broken { step, rule }));
    }
}
