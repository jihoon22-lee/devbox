//! What the tool does on its own, against the recorded traces and made-up lines.

mod fixes;
mod recorded;

use super::Part;
use super::open_tests::{Talk, answered};
use super::plain::{Plain, PlainSteers};
use super::turn_tests::{accepted, answer, asked, ended, instruct, opened, say, update};
use crate::adapter::antigravity::Antigravity;
use crate::adapter::opencode::OpenCode;
use crate::adapter::*;
use crate::model::{ChatAnswer, ChatChoice, ChatItemBody, ItemStatus, NoticeCode, SettingKey};
use serde_json::{Value, json};
use std::slice;
use std::time::Duration;

const CANNOT: &str = "이 답만 따로 멈출 수 없어 도구를 끝냈습니다. 도구가 띄운 작업도 함께 끝났습니다. \
     따로 띄운 프로그램은 남을 수 있습니다.";

fn secs(seconds: u64) -> Option<Duration> {
    Some(Duration::from_secs(seconds))
}

fn by_tool(turn: &str) -> Event {
    Event::TurnStarted {
        turn: turn.into(),
        by: TurnBy::Tool,
        quiet: false,
    }
}

fn by_user(turn: &str) -> Event {
    Event::TurnStarted {
        turn: turn.into(),
        by: TurnBy::User,
        quiet: false,
    }
}

fn closed_request(request: &str) -> Event {
    Event::RequestClosed {
        request: request.into(),
    }
}

/// A turn `g1-t1` the tool started with a text.
fn selfrun(part: &'static dyn Part) -> Talk {
    let mut talk = opened(part);
    let events = update(&mut talk, answer("m1", "one"));
    assert_eq!(events[0], by_tool("g1-t1"));
    talk
}

/// A turn `g1-t1` that answers `i1`.
fn running(part: &'static dyn Part) -> Talk {
    let mut talk = asked(part);
    update(&mut talk, answer("m1", "one"));
    talk
}

fn stop(talk: &mut Talk) -> Step {
    talk.feed(Input::Do(Command::Interrupt {
        turn: "g1-t1".into(),
    }))
}

fn permission(talk: &mut Talk, id: u64) -> Step {
    let params = json!({
        "sessionId": "n1",
        "toolCall": {"toolCallId": format!("c{id}"), "rawInput": {"command": "ls"}},
        "options": [
            {"optionId": "once", "kind": "allow_once"},
            {"optionId": "no", "kind": "reject_once"},
        ],
    });
    talk.line(&json!({"id": id, "method": "session/request_permission", "params": params}))
}

fn call(talk: &mut Talk, id: &str, status: &str, output: Value) -> Vec<Event> {
    let call = json!({
        "sessionUpdate": if status == "in_progress" { "tool_call" } else { "tool_call_update" },
        "toolCallId": id,
        "status": status,
        "rawInput": {"command": "sleep 1"},
        "rawOutput": output,
    });
    update(talk, call)
}

/// A command of OpenCode that went on in the background.
fn hide(talk: &mut Talk) {
    call(talk, "bg", "in_progress", Value::Null);
    let output = json!({"metadata": {"status": "running", "shellID": "sh_1"}});
    call(talk, "bg", "completed", output);
}

fn usage(talk: &mut Talk, meta: Value) -> Vec<Event> {
    let mut usage = json!({"sessionUpdate": "usage_update", "used": 1, "size": 10});
    if !meta.is_null() {
        usage["_meta"] = meta;
    }
    update(talk, usage)
}

/// The ids of the prompts written so far.
fn prompts(talk: &Talk) -> Vec<Value> {
    let prompts = talk.written.iter();
    let prompts = prompts.filter(|line| line["method"] == "session/prompt");
    prompts.map(|line| line["id"].clone()).collect()
}

fn reply(talk: &mut Talk, id: &Value) -> Vec<Event> {
    let result = json!({
        "stopReason": "end_turn",
        "usage": {"inputTokens": 1, "outputTokens": 2, "totalTokens": 3},
    });
    talk.line(&json!({"id": id, "result": result})).events
}

fn turns(events: &[Event]) -> Vec<Event> {
    let turns = events.iter().filter(|event| {
        matches!(
            event,
            Event::TurnStarted { .. } | Event::TurnEnded { .. } | Event::Accepted { .. }
        )
    });
    turns.cloned().collect()
}

fn notices(events: &[Event]) -> Vec<(NoticeCode, String, String)> {
    let notices = events.iter().filter_map(|event| match event {
        Event::Item(item) => match &item.body {
            ChatItemBody::Notice { code, text, .. } => {
                Some((*code, item.key.clone(), text.clone()))
            }
            _ => None,
        },
        _ => None,
    });
    notices.collect()
}

fn tokens(events: &[Event]) -> bool {
    events.iter().any(|event| matches!(event, Event::Tokens(_)))
}

fn wake(talk: &mut Talk) -> Step {
    talk.feed(Input::Wake)
}

fn steer(talk: &mut Talk, id: &str) -> Step {
    talk.feed(Input::Do(Command::Steer {
        id: id.into(),
        turn: "g1-t1".into(),
        content: say("more"),
    }))
}

#[test]
fn a_turn_ends_by_its_silence() {
    let quiet = ended("g1-t1", TurnEnd::Quiet);
    let stopped = ended("g1-t1", TurnEnd::Interrupted);

    // Not open yet, no turn, after the end.
    let mut talk = answered(
        &Plain,
        Open {
            generation: 1,
            folder: "/w".into(),
            ..Open::default()
        },
    );
    assert_eq!(talk.wake(), None);
    assert_eq!(wake(&mut talk).events, []);
    let mut talk = opened(&Plain);
    assert_eq!(talk.wake(), None);
    assert_eq!(wake(&mut talk).events, []);
    let mut talk = selfrun(&Plain);
    talk.feed(Input::Ended {
        code: Some(0),
        signal: None,
    });
    assert_eq!(talk.wake(), None);

    // A request or a call of the turn is open.
    let mut talk = selfrun(&Plain);
    permission(&mut talk, 1);
    assert_eq!(talk.wake(), None);
    assert_eq!(wake(&mut talk).events, []);
    let mut talk = selfrun(&Plain);
    call(&mut talk, "c", "in_progress", Value::Null);
    assert_eq!(talk.wake(), None);
    assert_eq!(wake(&mut talk).events, []);

    // Stopped by closing the conversation: the reply ends it.
    let mut talk = selfrun(&OpenCode);
    stop(&mut talk);
    assert_eq!(talk.wake(), None);
    assert_eq!(wake(&mut talk).events, []);

    // Cancelled, or refused.
    let mut talk = selfrun(&Plain);
    stop(&mut talk);
    assert_eq!(talk.wake(), secs(2));
    assert_eq!(turns(&wake(&mut talk).events), slice::from_ref(&stopped));
    assert_eq!(talk.wake(), None);
    let mut talk = selfrun(&Antigravity);
    permission(&mut talk, 1);
    talk.feed(Input::Do(Command::Answer {
        request: "g1-r1".into(),
        answer: ChatAnswer::Choice {
            choice: ChatChoice::RefuseAndStop,
        },
    }));
    call(&mut talk, "c1", "failed", Value::Null);
    assert_eq!(talk.wake(), secs(2));
    assert_eq!(turns(&wake(&mut talk).events), slice::from_ref(&stopped));

    // The end sign came.
    let mut talk = selfrun(&Antigravity);
    usage(&mut talk, Value::Null);
    assert_eq!(talk.wake(), secs(2));
    assert_eq!(
        turns(&wake(&mut talk).events),
        [ended("g1-t1", TurnEnd::Completed)]
    );

    // Nothing says when it is over.
    let mut talk = selfrun(&Plain);
    assert_eq!(talk.wake(), secs(20));
    assert_eq!(turns(&wake(&mut talk).events), slice::from_ref(&quiet));

    // Ours, with lines missing.
    let mut talk = running(&Plain);
    talk.feed(Input::Lost);
    assert_eq!(talk.wake(), secs(60));
    assert_eq!(turns(&wake(&mut talk).events), [quiet]);
    let mut talk = running(&Plain);
    stop(&mut talk);
    talk.feed(Input::Lost);
    assert_eq!(talk.wake(), secs(60));
    assert_eq!(turns(&wake(&mut talk).events), [stopped]);

    // Ours.
    let mut talk = running(&Plain);
    assert_eq!(talk.wake(), None);
    assert_eq!(wake(&mut talk).events, []);
}

#[test]
fn an_end_sign_holds_until_something_comes() {
    let mut talk = selfrun(&Antigravity);
    assert_eq!(talk.wake(), secs(20));
    usage(&mut talk, Value::Null);
    assert_eq!(talk.wake(), secs(2));
    update(&mut talk, answer("m1", "two"));
    assert_eq!(talk.wake(), secs(20));
    usage(&mut talk, Value::Null);
    usage(&mut talk, json!({"antigravity": {}}));
    assert_eq!(talk.wake(), secs(20));
}

#[test]
fn our_instruction_ends_the_run_of_the_tool() {
    for stops in [false, true] {
        let mut talk = selfrun(&Plain);
        permission(&mut talk, 1);
        let step = talk.give(instruct("i1", say("hi")));
        let write = step.writes[0].id;
        assert_eq!(step.events, []);
        if stops {
            stop(&mut talk);
        }
        // Before it is written, what comes is of the tool's turn and accepts nothing.
        let text = update(&mut talk, answer("m1", "two"));
        assert_eq!(turns(&text), []);
        let of_the_tool = |event: &Event| matches!(event, Event::Item(item) if item.turn.as_deref() == Some("g1-t1"));
        assert!(text.iter().any(of_the_tool), "{text:?}");
        let step = talk.give(Input::Wrote(write));
        let end = if stops {
            TurnEnd::Interrupted
        } else {
            TurnEnd::Completed
        };
        assert_eq!(turns(&step.events), [ended("g1-t1", end), by_user("g1-t2")]);
        if !stops {
            assert_eq!(step.events[0], closed_request("g1-r1"));
            let cancelled = &talk.written.last().expect("a reply")["result"];
            assert_eq!(*cancelled, json!({"outcome": {"outcome": "cancelled"}}));
        }
        // What comes after it is of ours.
        let text = update(&mut talk, answer("m2", "mine"));
        assert_eq!(turns(&text), [accepted("i1")]);
    }
}

#[test]
fn a_lost_end_is_not_waited_for_forever() {
    let lost = [
        Input::Lost,
        Input::TooLong {
            stream: Stream::Out,
        },
    ];
    let quiet = ended("g1-t1", TurnEnd::Quiet);
    for input in lost {
        let mut talk = running(&Plain);
        talk.feed(input);
        assert_eq!(talk.wake(), secs(60));
        assert_eq!(turns(&wake(&mut talk).events), slice::from_ref(&quiet));
        // What still comes is the tool's: the turn of `i1` was there.
        let text = update(&mut talk, answer("m2", "rest"));
        assert_eq!(turns(&text), [by_tool("g1-t2")]);
        let id = prompts(&talk)[0].clone();
        let late = reply(&mut talk, &id);
        assert!(tokens(&late));
        assert_eq!(turns(&late), [ended("g1-t2", TurnEnd::Completed)]);
    }

    // A steering instruction without any sign may be what goes on.
    let mut talk = running(&PlainSteers);
    steer(&mut talk, "s1");
    talk.feed(Input::Lost);
    assert_eq!(turns(&wake(&mut talk).events), slice::from_ref(&quiet));
    let text = update(&mut talk, answer("m2", "rest"));
    assert_eq!(turns(&text), [by_user("g1-t2")]);
    assert_eq!(talk.wake(), secs(60));
    let ids = prompts(&talk);
    let late = reply(&mut talk, &ids[0]);
    assert!(tokens(&late));
    assert_eq!(turns(&late), []);
    let late = reply(&mut talk, &ids[1]);
    assert_eq!(
        turns(&late),
        [accepted("s1"), ended("g1-t2", TurnEnd::Completed)]
    );

    // A new instruction's turn is not ended by the old reply.
    let mut talk = running(&Plain);
    talk.feed(Input::Lost);
    wake(&mut talk);
    let step = talk.feed(instruct("i2", say("next")));
    assert_eq!(turns(&step.events), [by_user("g1-t2")]);
    let ids = prompts(&talk);
    let late = reply(&mut talk, &ids[0]);
    assert!(tokens(&late));
    assert_eq!(turns(&late), []);
    let own = reply(&mut talk, &ids[1]);
    assert_eq!(
        turns(&own),
        [accepted("i2"), ended("g1-t2", TurnEnd::Completed)]
    );

    // Content before the new instruction is written is of the new one, never of the old.
    let mut talk = asked(&Plain);
    talk.feed(Input::Lost);
    wake(&mut talk);
    talk.give(instruct("i2", say("next")));
    let text = update(&mut talk, answer("m2", "new"));
    assert_eq!(turns(&text), [by_user("g1-t2"), accepted("i2")]);

    // Without a sign, the reply says that it was taken. An error says nothing.
    for error in [false, true] {
        let mut talk = asked(&Plain);
        talk.feed(Input::Lost);
        wake(&mut talk);
        let id = prompts(&talk)[0].clone();
        let late = if error {
            talk.error(-32603, "no").events
        } else {
            reply(&mut talk, &id)
        };
        let said = if error { vec![] } else { vec![accepted("i1")] };
        assert_eq!(turns(&late), said);
        let given_back =
            |event: &Event| matches!(event, Event::Returned { .. } | Event::Refused { .. });
        assert!(!late.iter().any(given_back));
    }

    // Nothing is said about a steering instruction that may not have been read.
    let mut talk = running(&OpenCode);
    steer(&mut talk, "s1");
    let id = talk.request()["id"].clone();
    talk.line(&json!({"id": id, "result": {"outcome": "injected"}}));
    talk.feed(Input::Lost);
    let step = wake(&mut talk);
    assert_eq!(turns(&step.events), [quiet]);
    assert_eq!(notices(&step.events), []);
}

#[test]
fn closing_the_conversation_stops_the_run() {
    let mut talk = selfrun(&OpenCode);
    call(&mut talk, "c1", "in_progress", Value::Null);
    permission(&mut talk, 1);
    let before = talk.written.len();
    let step = stop(&mut talk);
    assert_eq!(step.events, [closed_request("g1-r1")]);
    let wrote = &talk.written[before..];
    assert_eq!(wrote[0]["method"], "session/close");
    assert_eq!(wrote[0]["params"], json!({"sessionId": "n1"}));
    assert_eq!(
        wrote[1]["result"],
        json!({"outcome": {"outcome": "cancelled"}})
    );
    // Stopping again writes nothing.
    assert_eq!(stop(&mut talk).writes, []);
    let failed = call(&mut talk, "c1", "failed", Value::Null);
    let stopped = |event: &Event| {
        matches!(event, Event::Item(item) if matches!(
            item.body,
            ChatItemBody::Command { status: ItemStatus::Stopped, .. }
        ))
    };
    assert!(failed.iter().any(stopped), "{failed:?}");
    let step = talk.reply(json!({}));
    assert_eq!(turns(&step.events), []);
    assert_eq!(talk.asked(), "session/resume");
    assert_eq!(
        talk.request()["params"],
        json!({"sessionId": "n1", "cwd": "/w", "mcpServers": []})
    );
    let step = talk.reply(json!({}));
    assert_eq!(turns(&step.events), [ended("g1-t1", TurnEnd::Interrupted)]);
    assert_eq!(step.process, None);
}

#[test]
fn what_cannot_be_stopped_alone_ends_the_process() {
    for way in ["hidden", "close", "resume"] {
        let mut talk = opened(&OpenCode);
        if way == "hidden" {
            hide(&mut talk);
        } else {
            update(&mut talk, answer("m1", "one"));
        }
        let mut step = stop(&mut talk);
        if way == "resume" {
            talk.reply(json!({}));
        }
        if way != "hidden" {
            step = talk.error(-32603, "no");
        }
        assert_eq!(step.process, Some(ProcessStep::CloseInput), "{way}");
        assert_eq!(
            turns(&step.events),
            [ended("g1-t1", TurnEnd::Interrupted)],
            "{way}"
        );
        let told = notices(&step.events);
        assert_eq!(told.len(), 1, "{way}");
        assert_eq!((told[0].0, told[0].2.as_str()), (NoticeCode::Tool, CANNOT));
        assert!(told[0].1.starts_with("g1-t1/"), "{way}");
    }
}

#[test]
fn an_instruction_in_the_queue_is_not_given_back() {
    let mut talk = opened(&OpenCode);
    hide(&mut talk);
    let write = talk.give(instruct("i1", say("hi"))).writes[0].id;
    let step = stop(&mut talk);
    assert_eq!(step.process, Some(ProcessStep::CloseInput));
    assert_eq!(step.writes, []);
    let step = talk.give(Input::Wrote(write));
    assert_eq!((step.events, step.writes), (vec![], vec![]));
}

/// An Antigravity conversation with a card, a command and a `Set` under way in `g1-t1`.
fn busy() -> (Talk, Value) {
    let open = Open {
        generation: 1,
        folder: "/w".into(),
        ..Open::default()
    };
    let mut talk = answered(&Antigravity, open);
    let options = json!([{
        "id": "model", "category": "model", "currentValue": "a",
        "options": [{"value": "a"}, {"value": "b"}],
    }]);
    talk.reply(json!({"sessionId": "n1", "configOptions": options}));
    talk.feed(instruct("i1", say("hi")));
    let id = prompts(&talk)[0].clone();
    update(&mut talk, answer("m1", "one"));
    call(&mut talk, "c1", "in_progress", Value::Null);
    permission(&mut talk, 1);
    talk.feed(Input::Do(Command::Set {
        key: SettingKey::Model,
        value: Some("b".into()),
    }));
    (talk, id)
}

#[test]
fn a_dead_process_is_ended_once() {
    let (mut talk, id) = busy();
    let error = json!({"code": -32002, "message": "gone"});
    let step = talk.line(&json!({"id": id, "error": error}));
    assert_eq!(step.process, Some(ProcessStep::CloseInput));
    let command = |event: &Event| matches!(event, Event::Closed { key, status: ItemStatus::Stopped } if key == "g1-t1/2");
    assert!(step.events.iter().any(command), "{:?}", step.events);
    assert!(step.events.contains(&closed_request("g1-r1")));
    let failed = TurnEnd::Failed {
        reason: FailReason::Other,
        message: "gone".into(),
    };
    assert!(step.events.contains(&ended("g1-t1", failed)));
    let refused = Event::SettingRefused {
        key: SettingKey::Model,
        message: String::new(),
    };
    assert!(step.events.contains(&refused));
    assert_eq!(talk.wake(), secs(10));

    // Nothing more is read, and nothing is written.
    let written = talk.written.len();
    assert_eq!(update(&mut talk, answer("m2", "more")), []);
    let returned = |instruction: &str| Event::Returned {
        instruction: instruction.into(),
    };
    let commands = [
        (
            Command::Instruct {
                id: "i2".into(),
                content: say("a"),
                settings: Default::default(),
                images: vec![],
            },
            returned("i2"),
        ),
        (
            Command::Steer {
                id: "s1".into(),
                turn: "g1-t1".into(),
                content: say("a"),
            },
            returned("s1"),
        ),
        (
            Command::Compact,
            Event::CompactFailed {
                message: String::new(),
            },
        ),
        (
            Command::Interrupt {
                turn: "g1-t1".into(),
            },
            Event::InterruptFailed {
                turn: "g1-t1".into(),
            },
        ),
        (
            Command::Set {
                key: SettingKey::Model,
                value: None,
            },
            refused,
        ),
    ];
    for (command, event) in commands {
        assert_eq!(talk.feed(Input::Do(command)).events, [event]);
    }
    let late = Command::Answer {
        request: "g1-r1".into(),
        answer: ChatAnswer::Choice {
            choice: ChatChoice::AllowOnce,
        },
    };
    assert_eq!(talk.feed(Input::Do(late)), Step::default());
    assert_eq!(talk.written.len(), written);
    let step = wake(&mut talk);
    assert_eq!(step.process, Some(ProcessStep::Kill));
    assert_eq!(talk.wake(), None);
    assert_eq!(wake(&mut talk).process, None);
}

#[test]
fn a_dead_process_after_close() {
    let (mut talk, id) = busy();
    talk.feed(Input::Close);
    let error = json!({"code": -32002, "message": "gone"});
    let step = talk.line(&json!({"id": id, "error": error}));
    assert!(step.events.contains(&ended("g1-t1", TurnEnd::Interrupted)));
    assert_eq!(step.process, None);
    assert_eq!(talk.wake(), None);
    assert_eq!(wake(&mut talk).process, None);
}
