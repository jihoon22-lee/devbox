//! What a turn leaves open when it ends. All lines are made up.

use super::super::open_tests::Talk;
use super::super::turn_tests::{instruct, opened, say};
use super::*;
use crate::model::{ChatAnswer, ChatChoice};

use ItemStatus::Refused;

fn runs(talk: &mut Talk, id: &str) {
    update(
        talk,
        call(id, "run_command", json!({"CommandLine": "sleep 9"})),
    );
}

/// The tool asks whether it may run the command `id`, which the user turns down.
fn refused(talk: &mut Talk, id: &str) {
    runs(talk, id);
    let params = json!({
        "sessionId": "n1",
        "toolCall": {
            "toolCallId": id,
            "name": "run_command",
            "status": "pending",
            "rawInput": {"CommandLine": "sleep 9"},
        },
        "options": [
            {"optionId": "allow", "kind": "allow_once"},
            {"optionId": "deny", "kind": "reject_once"},
        ],
    });
    talk.line(&json!({"id": id, "method": "session/request_permission", "params": params}));
    talk.feed(Input::Do(Command::Answer {
        request: "g1-r1".into(),
        answer: ChatAnswer::Choice {
            choice: ChatChoice::RefuseAndStop,
        },
    }));
}

fn left(key: &str, status: ItemStatus) -> Event {
    Event::Closed {
        key: key.into(),
        status,
    }
}

/// Of `events` those that close something or end a turn.
fn ends(events: Vec<Event>) -> Vec<Event> {
    let ends = |event: &Event| matches!(event, Event::Closed { .. } | Event::TurnEnded { .. });
    events.into_iter().filter(ends).collect()
}

/// `g1-t1` left a command that runs. `g1-t2` has another one, and a call that is none.
fn two_turns() -> Talk {
    let mut talk = opened(&Antigravity);
    talk.feed(instruct("i1", say("hi")));
    runs(&mut talk, "a");
    talk.reply(json!({"stopReason": "end_turn"}));
    talk.feed(instruct("i2", say("more")));
    runs(&mut talk, "b");
    update(&mut talk, call("t", "read", json!({"a": 1})));
    talk
}

/// Nothing was written that stops them, and the tool does not say that they are over.
#[test]
fn a_refusal_stops_no_command() {
    for told in [true, false] {
        let mut talk = two_turns();
        refused(&mut talk, "c");
        if told {
            update(&mut talk, then("c", "failed", json!({})));
        }
        let events = ends(talk.reply(json!({"stopReason": "end_turn"})).events);
        let mut expected = vec![left("g1-t2/2", Stopped)];
        expected.extend((!told).then(|| left("g1-t2/3", Refused)));
        expected.push(ended("g1-t2", TurnEnd::Interrupted));
        assert_eq!(events, expected);
        for (id, key) in [("a", "g1-t1/1"), ("b", "g1-t2/1")] {
            let events = update(&mut talk, then(id, "completed", json!({})));
            let over = item(key, false, finished("sleep 9", "", None, Done));
            assert_eq!(events, [over]);
        }
    }
}

#[test]
fn a_cancel_stops_every_command() {
    for stops in [true, false] {
        let mut talk = two_turns();
        refused(&mut talk, "c");
        update(&mut talk, then("c", "failed", json!({})));
        if stops {
            let turn = "g1-t2".into();
            talk.feed(Input::Do(Command::Interrupt { turn }));
        }
        let reason = if stops { "end_turn" } else { "cancelled" };
        // The prompt's reply: a cancel is a notification.
        let events = ends(talk.reply(json!({"stopReason": reason})).events);
        let mut expected = ["g1-t1/1", "g1-t2/1", "g1-t2/2"]
            .map(|key| left(key, Stopped))
            .to_vec();
        expected.push(ended("g1-t2", TurnEnd::Interrupted));
        assert_eq!(events, expected);
    }
}
