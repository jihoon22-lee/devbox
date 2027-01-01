//! The subagents and timers of a tool, against the recorded traces and made-up lines.

mod recorded;

use super::open_tests::Talk;
use super::plain::PlainWorks;
use super::turn_tests::{answer, asked, ended, instruct, opened, say, update};
use crate::adapter::antigravity::Antigravity;
use crate::adapter::opencode::OpenCode;
use crate::adapter::*;
use crate::model::{ChatAnswer, ChatChoice, ChatItemBody, ChatRequest, ItemStatus, NoticeCode};
use serde_json::{Value, json};

const STOPPED_TOO: &str = "이 답을 멈추면서 하위 작업도 끝냈습니다.";
const NOT_ENDED: &str = "하위 작업을 따로 끝내지 못했습니다. 작업을 끝내면 함께 끝납니다.";
const NOT_ALONE: &str = "이 예약만 따로 끝낼 수 없습니다. 답을 중단하거나 작업을 끝내면 예약과 도구가 띄운 \
                         명령이 모두 끝납니다. 따로 띄운 프로그램은 남을 수 있습니다.";

fn news(of: &str, id: &str, rest: Value) -> Value {
    let mut params = json!({"rootSessionId": of, "childSessionId": id, "title": "kid"});
    for (name, value) in rest.as_object().expect("an object") {
        params[name] = value.clone();
    }
    json!({"method": "opencode/session/child_update", "params": params})
}

fn status(talk: &mut Talk, id: &str, status: &str) -> Vec<Event> {
    let line = news("n1", id, json!({"type": "status", "status": status}));
    talk.line(&line).events
}

fn titled(talk: &mut Talk, id: &str, title: &str) -> Vec<Event> {
    let rest = json!({"type": "status", "status": "running", "title": title});
    talk.line(&news("n1", id, rest)).events
}

fn child_call(talk: &mut Talk, id: &str, call: &str, status: &str) -> Vec<Event> {
    let update = json!({
        "sessionUpdate": if status == "in_progress" { "tool_call" } else { "tool_call_update" },
        "toolCallId": format!("{id}:{call}"),
        "status": status,
        "rawInput": {"command": "echo child"},
    });
    talk.line(&news("n1", id, json!({"type": "update", "update": update})))
        .events
}

fn child_asks(talk: &mut Talk, number: u64, id: &str, call: &str) -> Step {
    let params = json!({
        "sessionId": "n1",
        "toolCall": {
            "toolCallId": format!("{id}:{call}"),
            "rawInput": {"command": "echo child"},
            "_meta": {"opencode/child-session": {"id": id}},
        },
        "options": [
            {"optionId": "once", "kind": "allow_once"},
            {"optionId": "no", "kind": "reject_once"},
        ],
    });
    talk.line(&json!({"id": number, "method": "session/request_permission", "params": params}))
}

fn root_asks(talk: &mut Talk, number: u64) -> Step {
    let params = json!({
        "sessionId": "n1",
        "toolCall": {"toolCallId": "r", "rawInput": {"command": "ls"}},
        "options": [{"optionId": "once", "kind": "allow_once"}],
    });
    talk.line(&json!({"id": number, "method": "session/request_permission", "params": params}))
}

fn card(events: &[Event]) -> (Option<String>, ChatRequest) {
    let mut cards = events.iter().filter_map(|event| match event {
        Event::Item(item) => match &item.body {
            ChatItemBody::Request(card) => Some((item.turn.clone(), card.as_ref().clone())),
            _ => None,
        },
        _ => None,
    });
    cards.next().expect("a card")
}

fn works(events: &[Event]) -> Vec<Vec<(String, String)>> {
    let lists = events.iter().filter_map(|event| match event {
        Event::Work(Some(work)) => Some(
            work.iter()
                .map(|work| (work.id.clone(), work.command.clone()))
                .collect(),
        ),
        _ => None,
    });
    lists.collect()
}

fn list(work: &[(&str, &str)]) -> Vec<(String, String)> {
    let work = work.iter();
    work.map(|(id, command)| ((*id).into(), (*command).into()))
        .collect()
}

fn notices(events: &[Event]) -> Vec<(Option<String>, NoticeCode, String)> {
    let notices = events.iter().filter_map(|event| match event {
        Event::Item(item) => match &item.body {
            ChatItemBody::Notice { code, text, .. } => {
                Some((item.turn.clone(), *code, text.clone()))
            }
            _ => None,
        },
        _ => None,
    });
    notices.collect()
}

fn closed_request(request: &str) -> Event {
    Event::RequestClosed {
        request: request.into(),
    }
}

fn answer_card(talk: &mut Talk, request: &str, choice: ChatChoice) -> Step {
    talk.feed(Input::Do(Command::Answer {
        request: request.into(),
        answer: ChatAnswer::Choice { choice },
    }))
}

fn end_work(talk: &mut Talk, work: &str) -> Step {
    talk.feed(Input::Do(Command::EndWork { work: work.into() }))
}

fn stop(talk: &mut Talk, turn: &str) -> Step {
    talk.feed(Input::Do(Command::Interrupt { turn: turn.into() }))
}

fn done(talk: &mut Talk) -> Vec<Event> {
    talk.reply(json!({"stopReason": "end_turn"})).events
}

#[test]
fn only_changes_are_told() {
    let mut talk = opened(&OpenCode);
    let told = status(&mut talk, "s1", "created");
    assert_eq!(works(&told), [list(&[("s1", "kid")])]);
    assert!(
        told.iter()
            .any(|event| matches!(event, Event::Work(Some(work)) if work[0].subagent))
    );
    assert_eq!(status(&mut talk, "s1", "running"), []);
    let told = titled(&mut talk, "s1", "another");
    assert_eq!(works(&told), [list(&[("s1", "another")])]);
    // Neither an unknown word nor another conversation changes anything.
    let before = talk.saved();
    assert_eq!(status(&mut talk, "s1", "paused"), []);
    let other = news(
        "other",
        "s2",
        json!({"type": "status", "status": "created"}),
    );
    assert_eq!(talk.line(&other).events, []);
    assert_eq!(talk.saved(), before);
}

#[test]
fn the_end_of_a_subagent_closes_its_cards_and_calls() {
    for word in ["completed", "interrupted", "failed"] {
        let mut talk = opened(&OpenCode);
        status(&mut talk, "s1", "created");
        status(&mut talk, "s2", "created");
        child_call(&mut talk, "s1", "c", "in_progress");
        child_call(&mut talk, "s2", "c", "in_progress");
        child_asks(&mut talk, 1, "s1", "c");
        child_asks(&mut talk, 2, "s2", "c");
        let written = talk.written.len();
        let told = status(&mut talk, "s1", word);
        assert_eq!(talk.written.len(), written);
        assert_eq!(told[0], closed_request("g1-r1"), "{word}");
        let stopped = Event::Closed {
            key: "g1-x1".into(),
            status: ItemStatus::Stopped,
        };
        assert_eq!(told[1], stopped);
        assert_eq!(works(&told), [list(&[("s2", "kid")])]);
        assert_eq!(told.len(), 3);
    }
}

#[test]
fn a_subagent_does_not_touch_the_turn() {
    let mut talk = asked(&OpenCode);
    let call = child_call(&mut talk, "s1", "c", "in_progress");
    let request = child_asks(&mut talk, 1, "s1", "c").events;
    let events = [call, request].concat();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, Event::Accepted { .. } | Event::TurnStarted { .. })),
        "{events:?}"
    );
    let (turn, asked_of_child) = card(&events);
    assert_eq!(turn, None);
    assert_eq!(
        asked_of_child.answers,
        [ChatChoice::AllowOnce, ChatChoice::Refuse]
    );
    assert_eq!(asked_of_child.about.as_deref(), Some("g1-x1"));

    // Its text stays open over what a subagent does, and refusing one does not end ours.
    let mut talk = asked(&OpenCode);
    update(&mut talk, answer("m1", "one"));
    root_asks(&mut talk, 1);
    child_call(&mut talk, "s1", "c", "in_progress");
    child_asks(&mut talk, 2, "s1", "c");
    let step = answer_card(&mut talk, "g1-r2", ChatChoice::Refuse);
    assert_eq!(step.events, [closed_request("g1-r2")]);
    let refused = child_call(&mut talk, "s1", "c", "failed");
    assert!(
        matches!(&refused[..], [Event::Item(item)] if matches!(
            item.body,
            ChatItemBody::Command { status: ItemStatus::Refused, .. }
        )),
        "{refused:?}"
    );
    let step = answer_card(&mut talk, "g1-r1", ChatChoice::AllowOnce);
    assert_eq!(step.events, [closed_request("g1-r1")]);
    let events = done(&mut talk);
    assert!(
        events.contains(&ended("g1-t1", TurnEnd::Completed)),
        "{events:?}"
    );

    // A stop of ours ends no subagent and leaves its card; it still shows a new one.
    let mut talk = asked(&OpenCode);
    update(&mut talk, answer("m1", "one"));
    status(&mut talk, "s1", "created");
    child_call(&mut talk, "s1", "c", "in_progress");
    child_asks(&mut talk, 1, "s1", "c");
    let step = stop(&mut talk, "g1-t1");
    assert_eq!(step.events, []);
    let shown = child_asks(&mut talk, 2, "s1", "d").events;
    assert_eq!(card(&shown).0, None);
    let failed = child_call(&mut talk, "s1", "c", "failed");
    assert!(matches!(&failed[..], [Event::Item(item)] if matches!(
        item.body,
        ChatItemBody::Command { status: ItemStatus::Failed, .. }
    )));
    // Its cards and calls outlive the turn.
    let events = done(&mut talk);
    assert!(!events.contains(&closed_request("g1-r1")), "{events:?}");
}

#[test]
fn stopping_a_run_ends_its_subagents() {
    for told in [true, false] {
        let mut talk = opened(&OpenCode);
        status(&mut talk, "s1", "created");
        update(&mut talk, answer("m1", "one"));
        child_asks(&mut talk, 7, "s1", "c");
        let written = talk.written.len();
        let step = stop(&mut talk, "g1-t1");
        assert_eq!(step.events, [closed_request("g1-r1")]);
        let wrote = &talk.written[written..];
        let closes: Vec<&str> = wrote
            .iter()
            .filter(|line| line["method"] == "session/close")
            .filter_map(|line| line["params"]["sessionId"].as_str())
            .collect();
        assert_eq!(closes, ["s1", "n1"]);
        assert_eq!(wrote[2]["result"]["outcome"]["outcome"], "cancelled");
        let mut events = Vec::new();
        if told {
            events.extend(status(&mut talk, "s1", "interrupted"));
        } else {
            let child = talk.written[written]["id"].clone();
            events.extend(talk.line(&json!({"id":child,"result":{}})).events);
        }
        events.extend(talk.reply(json!({})).events);
        events.extend(talk.reply(json!({})).events);
        assert_eq!(works(&events), [list(&[])], "{told}");
        let turn = Some("g1-t1".to_owned());
        assert_eq!(
            notices(&events),
            [(turn, NoticeCode::Tool, STOPPED_TOO.to_owned())]
        );
        assert_eq!(events.last(), Some(&ended("g1-t1", TurnEnd::Interrupted)));
    }
}

/// The id of the latest `session/close`.
fn closing(talk: &Talk) -> Value {
    let mut closes = talk.written.iter().rev();
    let close = closes.find(|line| line["method"] == "session/close");
    close.expect("a close")["id"].clone()
}

#[test]
fn a_subagent_that_does_not_end() {
    for over in [false, true] {
        let mut talk = opened(&OpenCode);
        status(&mut talk, "s1", "created");
        let step = end_work(&mut talk, "s1");
        assert_eq!(step.events, []);
        assert_eq!(
            talk.written.last().map(|line| line["params"].clone()),
            Some(json!({"sessionId": "s1"}))
        );
        let id = closing(&talk);
        if over {
            status(&mut talk, "s1", "interrupted");
        }
        let error = json!({"code": -32603, "message": "no"});
        let events = talk.line(&json!({"id": id, "error": error})).events;
        if over {
            assert_eq!(events, []);
        } else {
            assert_eq!(works(&events), [list(&[("s1", "kid")])]);
            assert_eq!(
                notices(&events),
                [(None, NoticeCode::Tool, NOT_ENDED.to_owned())]
            );
        }
    }
    // One that is not listed is only listed again.
    let mut talk = opened(&OpenCode);
    let step = end_work(&mut talk, "s9");
    assert_eq!(step.writes, []);
    assert_eq!(step.events, [Event::Work(Some(Vec::new()))]);
}

/// A call of `schedule` that goes on after its turn.
fn timer(talk: &mut Talk, id: &str, prompt: &str) {
    let call = json!({
        "sessionUpdate": "tool_call",
        "toolCallId": id,
        "name": "schedule",
        "status": "in_progress",
        "rawInput": {"DurationSeconds": 5, "Prompt": prompt},
    });
    update(talk, call);
}

/// An Antigravity conversation at rest with these timers.
fn timed(prompts: &[&str]) -> Talk {
    let mut talk = asked(&Antigravity);
    for (n, prompt) in prompts.iter().enumerate() {
        timer(&mut talk, &format!("t{n}"), prompt);
    }
    done(&mut talk);
    talk
}

/// Only a cancel ends it.
#[test]
fn a_timer_outlives_a_turn_that_was_refused_or_failed() {
    let closed = |status| Event::Closed {
        key: "g1-t1/1".into(),
        status,
    };
    for way in ["refused", "failed", "cancelled"] {
        let mut talk = asked(&Antigravity);
        timer(&mut talk, "t0", "a");
        if way == "refused" {
            root_asks(&mut talk, 1);
            answer_card(&mut talk, "g1-r1", ChatChoice::RefuseAndStop);
        }
        let reason = match way {
            "refused" => "end_turn",
            "failed" => "refusal",
            _ => way,
        };
        let events = talk.reply(json!({"stopReason": reason})).events;
        if way == "cancelled" {
            assert!(events.contains(&closed(ItemStatus::Stopped)), "{events:?}");
            assert!(works(&events).is_empty(), "{way}");
        } else {
            assert!(events.contains(&closed(ItemStatus::Done)), "{way}");
            assert_eq!(works(&events), [list(&[("t0", "schedule: 5 a")])], "{way}");
        }
    }
}

#[test]
fn a_timer_is_ended_only_alone() {
    let mut talk = timed(&["a"]);
    let step = end_work(&mut talk, "t0");
    assert_eq!(step.events, []);
    let wrote = talk.written.last().expect("a line");
    assert_eq!(wrote["method"], "session/cancel");
    assert_eq!(wrote["params"], json!({"sessionId": "n1"}));

    let refused = |talk: &mut Talk| {
        let written = talk.written.len();
        let step = end_work(talk, "t0");
        assert_eq!(talk.written.len(), written);
        assert_eq!(works(&step.events).len(), 1);
        assert_eq!(
            notices(&step.events),
            [(None, NoticeCode::Tool, NOT_ALONE.to_owned())]
        );
    };
    // Two timers.
    refused(&mut timed(&["a", "b"]));
    // An open command.
    let mut talk = asked(&Antigravity);
    timer(&mut talk, "t0", "a");
    let command = json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "c",
        "status": "in_progress",
        "rawInput": {"command": "sleep 9"},
    });
    update(&mut talk, command);
    done(&mut talk);
    refused(&mut talk);
    // An open turn, or an instruction on its way.
    let mut talk = timed(&["a"]);
    talk.feed(instruct("i2", say("more")));
    refused(&mut talk);
}

#[test]
fn the_words_of_the_list_hide_nothing() {
    let mut talk = opened(&OpenCode);
    let told = titled(&mut talk, "s1", "a\rb");
    assert_eq!(works(&told), [list(&[("s1", "a\\u{d}b")])]);
    let told = titled(&mut talk, "s2", "");
    assert_eq!(
        works(&told),
        [list(&[("s1", "a\\u{d}b"), ("s2", "하위 작업")])]
    );
    let mut talk = asked(&Antigravity);
    timer(&mut talk, "t0", "\u{1b}[8m");
    let events = done(&mut talk);
    assert_eq!(works(&events), [list(&[("t0", "schedule: 5 \\u{1b}[8m")])]);
}

#[test]
fn only_two_hundred_are_listed() {
    let mut talk = opened(&OpenCode);
    assert_eq!(status(&mut talk, &"x".repeat(257), "created"), []);
    for n in 0..200 {
        status(&mut talk, &format!("s{n}"), "created");
    }
    assert_eq!(status(&mut talk, "s200", "created"), []);
    let events = status(&mut talk, "s0", "completed");
    assert_eq!(works(&events)[0].len(), 199);

    // Timers share the limit with them.
    let mut talk = asked(&PlainWorks);
    let subagent = |talk: &mut Talk, n: usize| {
        talk.line(&json!({"method": "made/child", "params": {"n": n}}))
            .events
    };
    for n in 0..199 {
        subagent(&mut talk, n);
    }
    for id in ["t0", "t1"] {
        let call = json!({
            "sessionUpdate": "tool_call",
            "toolCallId": id,
            "name": "later",
            "status": "in_progress",
            "rawInput": {"a": 1},
        });
        update(&mut talk, call);
    }
    let events = done(&mut talk);
    assert_eq!(works(&events)[0].len(), 200);
    assert_eq!(works(&events)[0][199].0, "t0");
    assert_eq!(subagent(&mut talk, 199), []);
}

/// All of it went with the process.
#[test]
fn an_ended_process_has_no_work() {
    let mut talk = timed(&["a"]);
    talk.feed(instruct("i2", say("more")));
    let step = talk.error(-32002, "gone");
    assert_eq!(works(&step.events), [list(&[])]);
    let written = talk.written.len();
    let step = end_work(&mut talk, "t0");
    assert_eq!(step.events, [Event::Work(Some(Vec::new()))]);
    assert_eq!(talk.written.len(), written);
}

#[test]
fn a_failed_child_close_survives_root_resume() {
    let mut talk = opened(&OpenCode);
    status(&mut talk, "s1", "created");
    update(&mut talk, answer("m1", "one"));
    let at = talk.written.len();
    stop(&mut talk, "g1-t1");
    let child = talk.written[at]["id"].clone();
    let mut events = talk
        .line(&json!({"id":child,"error":{"code":-1,"message":"no"}}))
        .events;
    events.extend(talk.reply(json!({})).events);
    events.extend(talk.reply(json!({})).events);
    assert!(!works(&events).contains(&list(&[])));
    assert!(
        notices(&events)
            .iter()
            .any(|(_, _, text)| text == NOT_ENDED)
    );
    assert!(!end_work(&mut talk, "s1").writes.is_empty());
}

#[test]
fn unanswered_and_new_children_survive_a_batch() {
    let mut talk = opened(&OpenCode);
    status(&mut talk, "s1", "created");
    update(&mut talk, answer("m1", "one"));
    let at = talk.written.len();
    stop(&mut talk, "g1-t1");
    let child = talk.written[at]["id"].clone();
    status(&mut talk, "s2", "created");
    talk.reply(json!({}));
    let events = talk.reply(json!({})).events;
    assert_eq!(works(&events), [list(&[("s1", "kid"), ("s2", "kid")])]);
    assert!(
        notices(&events)
            .iter()
            .any(|(_, _, text)| text == NOT_ENDED)
    );
    let late = talk.line(&json!({"id":child,"result":{}}));
    assert_eq!(works(&late.events), [list(&[("s2", "kid")])]);
}
