//! Steering and stopping, against the recorded traces and made-up lines.

mod recorded;

use super::Part;
use super::open_tests::{Talk, answered};
use super::plain::PlainSteers;
use super::replay::{ANTIGRAVITY, OPENCODE, replay};
use super::turn_tests::{accepted, answer, asked, ended, failed, open_with, say, update};
use crate::adapter::antigravity::Antigravity;
use crate::adapter::opencode::OpenCode;
use crate::adapter::*;
use crate::model::{ChatAnswer, ChatChoice, ChatItemBody, ItemStatus, NoticeCode, NoticeLevel};
use serde_json::{Value, json};

const TOOLS: [&dyn Part; 2] = [&OpenCode, &Antigravity];
const UNREAD: &str = "개입한 지시를 모델이 읽기 전에 답이 끝났습니다. 다음 지시를 보내면 함께 전해집니다. \
                      같은 지시를 다시 보내지 마세요.";

fn steer(talk: &mut Talk, id: &str, turn: &str) -> Step {
    talk.feed(Input::Do(Command::Steer {
        id: id.into(),
        turn: turn.into(),
        content: say("more"),
    }))
}

fn stop(talk: &mut Talk, turn: &str) -> Step {
    talk.feed(Input::Do(Command::Interrupt { turn: turn.into() }))
}

fn returned(instruction: &str) -> Event {
    Event::Returned {
        instruction: instruction.into(),
    }
}

fn closed_request(request: &str) -> Event {
    Event::RequestClosed {
        request: request.into(),
    }
}

/// An open conversation whose turn `g1-t1` answers `i1`.
fn running(part: &'static dyn Part) -> Talk {
    let mut talk = asked(part);
    update(&mut talk, answer("m1", "one"));
    talk
}

/// The id of the latest request the adapter wrote with this method.
fn request(talk: &Talk, method: &str) -> Value {
    let requests = talk.written.iter().rev();
    let mut requests = requests.filter(|line| line["method"] == method);
    requests.next().expect("a request")["id"].clone()
}

fn reply(talk: &mut Talk, id: &Value, result: Value) -> Vec<Event> {
    talk.line(&json!({"id": id, "result": result})).events
}

fn refuse(talk: &mut Talk, id: &Value, code: i64, message: &str) -> Vec<Event> {
    let error = json!({"code": code, "message": message});
    talk.line(&json!({"id": id, "error": error})).events
}

fn done() -> Value {
    json!({"stopReason": "end_turn"})
}

fn call(talk: &mut Talk, id: &str, status: &str) -> Vec<Event> {
    let call = json!({
        "sessionUpdate": if status == "in_progress" { "tool_call" } else { "tool_call_update" },
        "toolCallId": id,
        "status": status,
        "rawInput": {"command": "sleep 1"},
    });
    update(talk, call)
}

fn statuses(events: &[Event]) -> Vec<ItemStatus> {
    let commands = events.iter().filter_map(|event| match event {
        Event::Item(item) => match &item.body {
            ChatItemBody::Command { status, .. } => Some(*status),
            _ => None,
        },
        _ => None,
    });
    commands.collect()
}

fn notices(events: &[Event]) -> Vec<(NoticeLevel, NoticeCode, &str)> {
    let notices = events.iter().filter_map(|event| match event {
        Event::Item(item) => match &item.body {
            ChatItemBody::Notice { level, code, text } => Some((*level, *code, text.as_str())),
            _ => None,
        },
        _ => None,
    });
    notices.collect()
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

fn question(talk: &mut Talk, id: u64) -> Step {
    let params = json!({
        "sessionId": "n1",
        "mode": "form",
        "message": "Q",
        "requestedSchema": {"type": "object", "properties": {}},
    });
    talk.line(&json!({"id": id, "method": "elicitation/create", "params": params}))
}

fn choose(request: &str, choice: ChatChoice) -> Input<'static> {
    Input::Do(Command::Answer {
        request: request.into(),
        answer: ChatAnswer::Choice { choice },
    })
}

#[test]
fn an_instruction_for_no_open_turn_is_not_written() {
    for part in TOOLS {
        let returns = |talk: &mut Talk, turn: &str| {
            let step = steer(talk, "s1", turn);
            assert_eq!(step.writes, []);
            assert_eq!(step.events, [returned("s1")]);
        };
        // No turn.
        let mut talk = open_with(
            part,
            Open {
                generation: 1,
                folder: "/w".into(),
                ..Open::default()
            },
        );
        returns(&mut talk, "g1-t1");
        // Another turn.
        let mut talk = running(part);
        returns(&mut talk, "g1-t2");
        // After a stop.
        let mut talk = running(part);
        stop(&mut talk, "g1-t1");
        returns(&mut talk, "g1-t1");
        // After a refusal that ends the turn was written.
        let mut talk = running(part);
        permission(&mut talk, 1);
        talk.give(choose("g1-r1", ChatChoice::RefuseAndStop));
        returns(&mut talk, "g1-t1");
        // After `Close`.
        let mut talk = running(part);
        talk.give(Input::Close);
        returns(&mut talk, "g1-t1");
    }
}

#[test]
fn a_second_prompt_waits_for_its_own_sign() {
    let mut talk = asked(&Antigravity);
    let first = request(&talk, "session/prompt");
    assert_eq!(steer(&mut talk, "i2", "g1-t1").events, []);
    let second = request(&talk, "session/prompt");
    let told = update(&mut talk, answer("m1", "one"));
    assert_eq!(told[0], accepted("i1"));
    assert!(!told.contains(&accepted("i2")));
    assert_eq!(reply(&mut talk, &first, done()), []);
    assert_eq!(update(&mut talk, answer("m2", "two"))[0], accepted("i2"));
    let told = reply(&mut talk, &second, done());
    assert_eq!(told.last(), Some(&ended("g1-t1", TurnEnd::Completed)));

    // Three in a row are accepted one at a time.
    let mut talk = running(&Antigravity);
    let first = request(&talk, "session/prompt");
    steer(&mut talk, "i2", "g1-t1");
    let second = request(&talk, "session/prompt");
    steer(&mut talk, "i3", "g1-t1");
    let third = request(&talk, "session/prompt");
    assert_eq!(reply(&mut talk, &first, done()), []);
    let told = update(&mut talk, answer("m2", "two"));
    assert!(told.contains(&accepted("i2")) && !told.contains(&accepted("i3")));
    assert_eq!(reply(&mut talk, &second, done()), []);
    assert!(update(&mut talk, answer("m3", "three")).contains(&accepted("i3")));
    let told = reply(&mut talk, &third, done());
    assert_eq!(told.last(), Some(&ended("g1-t1", TurnEnd::Completed)));
}

#[test]
fn what_was_not_taken_does_not_fail_the_turn() {
    const WAITS: &str = "Can't add this prompt to session n1";
    let second = |talk: &mut Talk| {
        steer(talk, "i2", "g1-t1");
        request(talk, "session/prompt")
    };
    // After the first answer: the turn ends as that one said.
    let mut talk = running(&Antigravity);
    let first = request(&talk, "session/prompt");
    let added = second(&mut talk);
    assert_eq!(reply(&mut talk, &first, done()), []);
    let told = refuse(&mut talk, &added, -32603, WAITS);
    assert_eq!(told[0], returned("i2"));
    assert_eq!(told.last(), Some(&ended("g1-t1", TurnEnd::Completed)));
    // Before it: the turn goes on.
    let mut talk = running(&Antigravity);
    let added = second(&mut talk);
    assert_eq!(refuse(&mut talk, &added, -32603, WAITS), [returned("i2")]);
    // One that could not be written after the first answer.
    let mut talk = running(&Antigravity);
    let first = request(&talk, "session/prompt");
    let step = talk.give(Input::Do(Command::Steer {
        id: "i2".into(),
        turn: "g1-t1".into(),
        content: say("more"),
    }));
    assert_eq!(reply(&mut talk, &first, done()), []);
    let told = talk.give(Input::NotWritten(step.writes[0].id)).events;
    assert_eq!(told[0], returned("i2"));
    assert_eq!(told.last(), Some(&ended("g1-t1", TurnEnd::Completed)));
}

/// Made up: the first of two instructions of a turn is answered with an error.
#[test]
fn an_earlier_error_is_not_lost() {
    const WAITS: &str = "Can't add this prompt to session n1";
    let warned = [(NoticeLevel::Warning, NoticeCode::Tool, "boom")];
    let two = || {
        let mut talk = running(&Antigravity);
        let first = request(&talk, "session/prompt");
        steer(&mut talk, "i2", "g1-t1");
        let second = request(&talk, "session/prompt");
        (talk, first, second)
    };
    // The later one ends the turn well.
    let (mut talk, first, second) = two();
    assert_eq!(refuse(&mut talk, &first, -32603, "boom"), []);
    let told = reply(&mut talk, &second, done());
    assert_eq!(notices(&told), warned);
    assert_eq!(told.last(), Some(&ended("g1-t1", TurnEnd::Completed)));
    // The later one was not taken: the error is the end, and told once.
    let (mut talk, first, second) = two();
    refuse(&mut talk, &first, -32603, "boom");
    let told = refuse(&mut talk, &second, -32603, WAITS);
    assert_eq!(notices(&told), []);
    let end = failed(FailReason::Other, "boom");
    assert_eq!(told.last(), Some(&ended("g1-t1", end)));
    // Stopped: the end says nothing of it.
    let (mut talk, first, second) = two();
    refuse(&mut talk, &first, -32603, "boom");
    stop(&mut talk, "g1-t1");
    let told = reply(&mut talk, &second, done());
    assert_eq!(notices(&told)[0], warned[0]);
}

#[test]
fn steering_that_fails_is_told() {
    let steered = || {
        let mut talk = running(&OpenCode);
        steer(&mut talk, "i2", "g1-t1");
        let id = request(&talk, "_session/steering");
        (talk, id)
    };
    let (mut talk, id) = steered();
    let told = refuse(&mut talk, &id, -32602, "Invalid params: no");
    let refused = Event::Refused {
        instruction: "i2".into(),
        message: "Invalid params: no".into(),
    };
    assert_eq!(told, [refused]);
    let (mut talk, id) = steered();
    assert_eq!(refuse(&mut talk, &id, -32603, "lost"), []);
    for result in [json!({"outcome": "later"}), json!({})] {
        let (mut talk, id) = steered();
        assert_eq!(reply(&mut talk, &id, result), []);
    }
    let mut talk = running(&OpenCode);
    let step = talk.give(Input::Do(Command::Steer {
        id: "i2".into(),
        turn: "g1-t1".into(),
        content: say("more"),
    }));
    let events = talk.give(Input::NotWritten(step.writes[0].id)).events;
    assert_eq!(events, [returned("i2")]);
}

#[test]
fn an_unread_instruction_is_told_once() {
    let unread = [(NoticeLevel::Info, NoticeCode::Tool, UNREAD)];
    let cancelled = || json!({"stopReason": "cancelled"});
    // OpenCode: injected, then stopped.
    let steered = || {
        let mut talk = running(&OpenCode);
        let prompt = request(&talk, "session/prompt");
        steer(&mut talk, "i2", "g1-t1");
        let id = request(&talk, "_session/steering");
        let told = reply(&mut talk, &id, json!({"outcome": "injected"}));
        assert_eq!(told, [accepted("i2")]);
        (talk, prompt)
    };
    let (mut talk, prompt) = steered();
    let told = reply(&mut talk, &prompt, cancelled());
    assert_eq!(notices(&told), unread);
    assert!(matches!(told.last(), Some(Event::TurnEnded { .. })));
    // The end of an answer says the same of it.
    let (mut talk, prompt) = steered();
    assert_eq!(notices(&reply(&mut talk, &prompt, done())), unread);
    // Something new came: it was read.
    let (mut talk, prompt) = steered();
    update(&mut talk, answer("m2", "read"));
    assert_eq!(notices(&reply(&mut talk, &prompt, cancelled())), []);
    // Antigravity: accepted by its own answer to a cancel.
    let two = || {
        let mut talk = running(&Antigravity);
        let first = request(&talk, "session/prompt");
        steer(&mut talk, "i2", "g1-t1");
        let second = request(&talk, "session/prompt");
        assert_eq!(reply(&mut talk, &first, done()), []);
        (talk, second)
    };
    let (mut talk, second) = two();
    assert_eq!(notices(&reply(&mut talk, &second, cancelled())), unread);
    let (mut talk, second) = two();
    update(&mut talk, answer("m2", "read"));
    assert_eq!(notices(&reply(&mut talk, &second, cancelled())), []);
    // A completed answer of a second prompt has read it.
    let (mut talk, second) = two();
    assert_eq!(notices(&reply(&mut talk, &second, done())), []);
}

#[test]
fn one_stop_closes_every_request() {
    for part in TOOLS {
        let mut talk = running(part);
        permission(&mut talk, 1);
        permission(&mut talk, 2);
        question(&mut talk, 3);
        let step = stop(&mut talk, "g1-t1");
        let written = super::replay::written(&step);
        let cancelled = json!({"outcome": {"outcome": "cancelled"}});
        assert_eq!(written[0]["method"], "session/cancel");
        assert_eq!(written[0]["params"], json!({"sessionId": "n1"}));
        assert!(written[0].get("id").is_none());
        let replies: Vec<(&Value, &Value)> = written[1..]
            .iter()
            .map(|line| (&line["id"], &line["result"]))
            .collect();
        let question_reply = json!({"action": "cancel"});
        assert_eq!(
            replies,
            [
                (&json!(1), &cancelled),
                (&json!(2), &cancelled),
                (&json!(3), &question_reply),
            ]
        );
        let closed: Vec<&Event> = step
            .events
            .iter()
            .filter(|event| matches!(event, Event::RequestClosed { .. }))
            .collect();
        let expected = ["g1-r1", "g1-r2", "g1-r3"].map(closed_request);
        assert_eq!(closed, expected.iter().collect::<Vec<_>>());
        // A late request gets no card.
        let step = permission(&mut talk, 4);
        assert_eq!(step.events, []);
        assert_eq!(super::replay::written(&step)[0]["result"], cancelled);

        // Nothing is written for a card that has its reply already.
        let mut talk = running(part);
        permission(&mut talk, 1);
        talk.give(choose("g1-r1", ChatChoice::AllowOnce));
        let step = talk.give(Input::Do(Command::Interrupt {
            turn: "g1-t1".into(),
        }));
        assert_eq!(step.writes.len(), 1);
        assert!(step.events.contains(&closed_request("g1-r1")));
    }
}

#[test]
fn after_a_stop_everything_is_stopped() {
    for part in TOOLS {
        // A call of this turn, and a command an earlier one left.
        let mut talk = running(part);
        let prompt = request(&talk, "session/prompt");
        call(&mut talk, "old", "in_progress");
        reply(&mut talk, &prompt, done());
        talk.feed(super::turn_tests::instruct("i2", say("again")));
        let prompt = request(&talk, "session/prompt");
        call(&mut talk, "new", "in_progress");
        stop(&mut talk, "g1-t2");
        for id in ["new", "old"] {
            assert_eq!(
                statuses(&call(&mut talk, id, "failed")),
                [ItemStatus::Stopped]
            );
        }
        let told = reply(&mut talk, &prompt, done());
        assert_eq!(told.last(), Some(&ended("g1-t2", TurnEnd::Interrupted)));
        // An error is an interrupted turn too.
        let mut talk = running(part);
        let prompt = request(&talk, "session/prompt");
        stop(&mut talk, "g1-t1");
        let told = refuse(&mut talk, &prompt, -32603, "boom");
        assert_eq!(told.last(), Some(&ended("g1-t1", TurnEnd::Interrupted)));
    }
}

#[test]
fn a_stop_that_did_not_arrive() {
    let mut talk = running(&OpenCode);
    let prompt = request(&talk, "session/prompt");
    call(&mut talk, "c", "in_progress");
    let step = talk.give(Input::Do(Command::Interrupt {
        turn: "g1-t1".into(),
    }));
    let events = talk.give(Input::NotWritten(step.writes[0].id)).events;
    let failed_stop = Event::InterruptFailed {
        turn: "g1-t1".into(),
    };
    assert_eq!(events, [failed_stop]);
    assert_eq!(
        statuses(&call(&mut talk, "c", "failed")),
        [ItemStatus::Failed]
    );
    let told = reply(&mut talk, &prompt, done());
    assert_eq!(told.last(), Some(&ended("g1-t1", TurnEnd::Completed)));
}

#[test]
fn a_wrong_turn_is_not_stopped() {
    for part in TOOLS {
        for mut talk in [running(part), answered(part, Open::default())] {
            let step = stop(&mut talk, "g1-t9");
            assert_eq!(step.writes, []);
            let failed = Event::InterruptFailed {
                turn: "g1-t9".into(),
            };
            assert_eq!(step.events, [failed]);
        }
    }
}

#[test]
fn steering_is_told_when_it_changes() {
    let told = |events: &[Event]| -> Vec<bool> {
        let features = events.iter().filter_map(|event| match event {
            Event::Features(features) => Some(features.steer),
            _ => None,
        });
        features.collect()
    };
    let parts: [(&'static dyn Part, bool); 3] = [
        (&PlainSteers, true),
        (&Antigravity, true),
        (&OpenCode, false),
    ];
    for (part, changes) in parts {
        let mut talk = running(part);
        let asked = permission(&mut talk, 1);
        let second = permission(&mut talk, 2);
        let expected: &[bool] = if changes { &[false] } else { &[] };
        assert_eq!(told(&asked.events), expected);
        assert_eq!(told(&second.events), [] as [bool; 0]);
        let first = talk.feed(choose("g1-r1", ChatChoice::AllowOnce));
        assert_eq!(told(&first.events), [] as [bool; 0]);
        let last = talk.feed(choose("g1-r2", ChatChoice::AllowOnce));
        let expected: &[bool] = if changes { &[true] } else { &[] };
        assert_eq!(told(&last.events), expected);
        // What is not told as possible is not written.
        permission(&mut talk, 3);
        let step = steer(&mut talk, "s1", "g1-t1");
        assert_eq!(step.writes.is_empty(), changes);
        // The end of the turn takes the card with it.
        let prompt = if changes {
            request(&talk, "session/prompt")
        } else {
            let first = talk
                .written
                .iter()
                .find(|l| l["method"] == "session/prompt");
            first.expect("a prompt")["id"].clone()
        };
        let events = reply(&mut talk, &prompt, done());
        let expected: &[bool] = if changes { &[true] } else { &[] };
        assert_eq!(told(&events), expected);
    }
}

fn prompts(talk: &Talk) -> Vec<Value> {
    let lines = talk.written.iter();
    let prompts = lines.filter(|line| line["method"] == "session/prompt");
    prompts.map(|line| line["id"].clone()).collect()
}

#[test]
fn nothing_is_compacted_while_a_steering_request_waits() {
    let mut talk = running(&OpenCode);
    steer(&mut talk, "s1", "g1-t1");
    let asked = request(&talk, "_session/steering");
    let first = prompts(&talk).remove(0);
    reply(&mut talk, &first, done());
    let step = talk.feed(Input::Do(Command::Compact));
    assert_eq!(step.writes, []);
    let refused = Event::CompactFailed {
        message: "도구가 일하는 중입니다.".into(),
    };
    assert_eq!(step.events, [refused]);
    reply(&mut talk, &asked, json!({"outcome": "promptRequired"}));
    assert_eq!(talk.feed(Input::Do(Command::Compact)).writes.len(), 1);
}

#[test]
fn an_error_after_a_stop_is_not_told_as_an_earlier_one() {
    for stopped_first in [true, false] {
        let mut talk = running(&Antigravity);
        steer(&mut talk, "s1", "g1-t1");
        let waiting = prompts(&talk);
        if stopped_first {
            stop(&mut talk, "g1-t1");
        }
        let mut events = refuse(&mut talk, &waiting[0], -32603, "context canceled");
        if !stopped_first {
            stop(&mut talk, "g1-t1");
        }
        events.extend(refuse(&mut talk, &waiting[1], -32603, "context canceled"));
        let warned = events.iter().any(|event| {
            matches!(event, Event::Item(item)
                if matches!(item.body, ChatItemBody::Notice { level: NoticeLevel::Warning, .. }))
        });
        assert_eq!(warned, !stopped_first, "{events:?}");
    }
}

#[test]
fn an_instruction_content_followed_is_never_given_back() {
    let mut talk = running(&Antigravity);
    steer(&mut talk, "i2", "g1-t1");
    steer(&mut talk, "i3", "g1-t1");
    let waiting = prompts(&talk);
    reply(&mut talk, &waiting[0], done());
    let events = update(&mut talk, answer("m2", "two"));
    assert!(events.contains(&Event::Accepted {
        instruction: "i2".into()
    }));
    let events = refuse(&mut talk, &waiting[1], -32603, "Can't add this prompt");
    let given_back = |e: &Event| matches!(e, Event::Returned { .. } | Event::Refused { .. });
    assert!(!events.iter().any(given_back), "{events:?}");
}
