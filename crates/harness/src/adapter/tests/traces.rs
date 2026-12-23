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

fn turn(turn: &str) -> Event {
    Event::TurnStarted {
        turn: turn.into(),
        by: TurnBy::User,
        quiet: false,
    }
}

fn turn_done(turn: &str) -> Event {
    Event::TurnEnded {
        turn: turn.into(),
        end: TurnEnd::Completed,
    }
}

fn refused() -> Event {
    Event::Refused {
        instruction: "i".into(),
        message: String::new(),
    }
}

fn returned() -> Event {
    Event::Returned {
        instruction: "i".into(),
    }
}

fn finished() -> Event {
    Event::Finished {
        instruction: "i".into(),
    }
}

fn request_item(open: bool, state: RequestState) -> Event {
    let request = ChatRequest {
        id: "r".into(),
        state,
        ..ChatRequest::default()
    };
    item("r", open, ChatItemBody::Request(request))
}

fn set_effort() -> Input<'static> {
    Input::Do(Command::Set {
        key: SettingKey::Effort,
        value: None,
    })
}

#[test]
fn a_set_is_settled_by_its_own_key() {
    let effort = ReportedSettings {
        effort: Some("high".into()),
        ..ReportedSettings::default()
    };
    let refused = Event::SettingRefused {
        key: SettingKey::Effort,
        message: String::new(),
    };
    for event in [Event::Reported(effort), refused] {
        let trace = after_open(vec![(set_effort(), Step::default()), line(vec![event])]);
        assert_eq!(check_contract(&trace), Ok(()));
    }
}

#[test]
fn every_rule_has_a_trace_that_breaks_it() {
    let asked = |events| after_open(vec![(instruct("i"), Step::default()), line(events)]);
    let said = |events| after_open(vec![line(events)]);
    let over = "no Finished for an instruction that was refused or returned";
    let request = "a request is an open Request item";
    let open_item = || {
        let body = ChatItemBody::Answer {
            text: String::new(),
            questions: Vec::new(),
        };
        item("a", true, body)
    };
    let append = |key: &str| Event::Append {
        key: key.into(),
        text: "x".into(),
    };
    let model = ReportedSettings {
        model: Some("m".into()),
        ..ReportedSettings::default()
    };
    let again = Event::Opened {
        conversation: "c".into(),
        version: None,
        replaced: false,
    };
    let cases = [
        (
            "a closed request item",
            said(vec![request_item(false, RequestState::Open)]),
            request,
        ),
        (
            "a request that is not waiting",
            said(vec![request_item(true, RequestState::Gone)]),
            request,
        ),
        (
            "Finished after Refused",
            asked(vec![refused(), finished()]),
            over,
        ),
        (
            "Finished after Returned",
            asked(vec![returned(), finished()]),
            over,
        ),
        (
            "Refused after Finished",
            asked(vec![finished(), refused()]),
            "an instruction ends only once",
        ),
        (
            "two turns for one instruction given mid-turn",
            after_open(vec![
                line(vec![started(TurnBy::Tool)]),
                (instruct("i"), Step::default()),
                line(vec![
                    ended(TurnEnd::Completed),
                    turn("u"),
                    turn_done("u"),
                    turn("v"),
                    turn_done("v"),
                ]),
            ]),
            "a user turn answers an instruction",
        ),
        (
            "another setting reported",
            after_open(vec![
                (set_effort(), Step::default()),
                line(vec![Event::Reported(model)]),
            ]),
            "every Set finishes",
        ),
        (
            "two turns open",
            said(vec![started(TurnBy::Tool), turn("u")]),
            "one turn is open at a time",
        ),
        (
            "Opened twice",
            said(vec![again]),
            "Opened or OpenFailed comes exactly once",
        ),
        (
            "Append to a closed item",
            said(vec![answer(), append("a")]),
            "Append only to an open item",
        ),
        (
            "Append to an unknown item",
            said(vec![append("z")]),
            "Append only to an open item",
        ),
        (
            "an item left open",
            said(vec![
                started(TurnBy::Tool),
                open_item(),
                ended(TurnEnd::Completed),
            ]),
            "a turn's items are closed when it ends",
        ),
    ];
    let missed: Vec<_> = cases
        .into_iter()
        .filter_map(|(name, trace, rule)| {
            let broken = check_contract(&trace).map_err(|broken| broken.rule);
            (broken != Err(rule)).then_some((name, broken))
        })
        .collect();
    assert_eq!(missed, []);
}
