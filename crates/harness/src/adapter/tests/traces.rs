//! That the contract check catches a broken promise.

mod settings;
mod waits;

use super::{Broken, check_contract};
use crate::adapter::*;
use crate::model::text;
use crate::model::*;

fn content() -> ChatContent {
    ChatContent::Text {
        text: "hi".into(),
        images: vec![],
    }
}

fn instruct(id: &str) -> Input<'static> {
    Input::Do(Command::Instruct {
        id: id.into(),
        content: content(),
        settings: ChosenSettings::default(),
        images: vec![],
    })
}

fn gives(events: Vec<Event>) -> Step {
    Step {
        events,
        ..Step::default()
    }
}

pub(super) fn line(events: Vec<Event>) -> (Input<'static>, Step) {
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

pub(super) fn request() -> Event {
    let request = ChatRequest {
        id: "r".into(),
        state: RequestState::Open,
        ..ChatRequest::default()
    };
    item("r", true, ChatItemBody::Request(request))
}

pub(super) fn answer_request() -> Input<'static> {
    let answer = ChatAnswer::Choice {
        choice: ChatChoice::Refuse,
    };
    Input::Do(Command::Answer {
        request: "r".into(),
        answer,
    })
}

pub(super) fn after_open(steps: Vec<(Input<'static>, Step)>) -> Vec<(Input<'static>, Step)> {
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
    // After lines were lost, a turn taken for the answer may not have been it: the answer's
    // own turn follows, and its `Accepted` may come after items.
    let trace = after_lost(vec![
        turn("u"),
        answer(),
        turn_done("u"),
        turn("v"),
        accepted(),
        turn_done("v"),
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

fn after_lost(events: Vec<Event>) -> Vec<(Input<'static>, Step)> {
    after_open(vec![
        (instruct("i"), Step::default()),
        (Input::Lost, Step::default()),
        line(events),
    ])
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

fn set(key: SettingKey, value: Option<&str>) -> Input<'static> {
    Input::Do(Command::Set {
        key,
        value: value.map(str::to_owned),
    })
}

fn set_effort() -> Input<'static> {
    set(SettingKey::Effort, None)
}

#[test]
fn what_a_tool_did_comes_written_out() {
    let command = |command: &str, folder: Option<&str>| ChatItemBody::Command {
        command: command.into(),
        folder: folder.map(str::to_owned),
        output: ChatOutput {
            text: "\u{1b}".into(),
            left_out: 0,
        },
        exit_code: None,
        status: ItemStatus::Done,
    };
    let files = |path: &str, to: &str| ChatItemBody::Files {
        files: vec![ChatFile {
            path: path.into(),
            change: ChatFileChange::Move { to: to.into() },
            ..ChatFile::default()
        }],
        more: 0,
        status: ItemStatus::Done,
    };
    let used = |name: &str, server: &str, input: &str| ChatItemBody::Tool {
        name: name.into(),
        server: Some(server.into()),
        input: input.into(),
        output: ChatOutput::default(),
        status: ItemStatus::Done,
    };
    let asked = |subject: &str| {
        request_of(ChatAsk::Permission {
            action: PermissionAction::Command,
            subject: subject.into(),
            folder: None,
            files: Vec::new(),
            reason: None,
        })
    };
    let done = |body| item("r", false, body);
    let waiting = |body| item("r", true, body);
    let work = |command: &str| {
        Event::Work(Some(vec![ChatWork {
            subagent: false,
            id: "w".into(),
            command: command.into(),
            turn: None,
            process: false,
        }]))
    };
    // Each text is told once as it is and once through `visible`.
    type Told<'a> = &'a dyn Fn(&str) -> Event;
    let rows: [(&str, Told<'_>); 10] = [
        ("echo a\rls", &|t| done(command(t, None))),
        ("/w\u{202e}", &|t| done(command("ls", Some(t)))),
        ("\u{1b}[8m", &|t| done(files(t, "/w/b"))),
        ("\u{1b}[8m", &|t| done(files("/w/a", t))),
        ("\u{1b}[8m", &|t| done(used("n", "s", t))),
        ("\u{7}", &|t| done(used(t, "s", "{}"))),
        ("\u{7}", &|t| done(used("n", t, "{}"))),
        ("rm\u{202e}x", &|t| waiting(asked(t))),
        ("rm\u{202e}x", &|t| done(answer_with(t))),
        ("sleep 9\u{1b}", &|t| work(t)),
    ];
    for (row, (raw, event)) in rows.into_iter().enumerate() {
        let found = check_contract(&after_open(vec![line(vec![event(raw)])]));
        let found = found.map_err(|broken| broken.rule);
        assert_eq!(found, Err("what a tool did is written out"), "row {row}");
        let written = after_open(vec![line(vec![event(&text::visible(raw))])]);
        assert_eq!(check_contract(&written), Ok(()), "row {row}");
    }
}

fn request_of(ask: ChatAsk) -> ChatItemBody {
    ChatItemBody::Request(ChatRequest {
        id: "r".into(),
        state: RequestState::Open,
        ask,
        ..ChatRequest::default()
    })
}

fn answer_with(label: &str) -> ChatItemBody {
    ChatItemBody::Answer {
        text: String::new(),
        questions: vec![ChatField {
            label: label.into(),
            ..ChatField::default()
        }],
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
            "a refusal with no Set waiting",
            said(vec![Event::SettingRefused {
                key: SettingKey::Effort,
                message: String::new(),
            }]),
            "SettingRefused only for a Set",
        ),
        (
            "a third turn for one instruction open at Lost",
            after_lost(vec![
                turn("u"),
                turn_done("u"),
                turn("v"),
                turn_done("v"),
                turn("w"),
                turn_done("w"),
            ]),
            "a user turn answers an instruction",
        ),
        (
            "Refused after Accepted, after Lost",
            after_lost(vec![accepted(), refused()]),
            "an instruction ends only once",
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

#[test]
fn a_tool_that_is_ended_without_close_leaves_nothing_open() {
    let open_item = || {
        let body = ChatItemBody::Answer {
            text: String::new(),
            questions: Vec::new(),
        };
        item("a", true, body)
    };
    let ending = |events| {
        let (input, mut step) = line(events);
        step.process = Some(ProcessStep::Terminate);
        (input, step)
    };
    let all = vec![started(TurnBy::Tool), request(), open_item()];
    let closed = vec![
        Event::Closed {
            key: "a".into(),
            status: ItemStatus::Stopped,
        },
        Event::RequestClosed {
            request: "r".into(),
        },
        ended(TurnEnd::Interrupted),
    ];
    for trace in [
        after_open(vec![line(all), ending(closed)]),
        after_open(vec![
            line(vec![open_item()]),
            (Input::Close, Step::default()),
            ending(vec![]),
        ]),
    ] {
        assert_eq!(check_contract(&trace), Ok(()));
    }
    let rule = "a tool that is ended without Close leaves nothing open";
    for (name, left) in [
        ("a turn", started(TurnBy::Tool)),
        ("a request", request()),
        ("an item", open_item()),
    ] {
        let trace = after_open(vec![ending(vec![left])]);
        assert_eq!(
            check_contract(&trace),
            Err(Broken { step: 2, rule }),
            "{name}"
        );
    }
}
