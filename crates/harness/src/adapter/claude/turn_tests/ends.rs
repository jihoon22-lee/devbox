//! How a turn ends and why.

use super::*;

#[test]
fn failures_have_a_reason() {
    use FailReason::{ContextFull, Network, Other, Server, SignIn, UsageLimit};
    let end = |api: Value, more: Value| {
        let mut drive = given("one", text("hi"));
        drive.line(&life("one", "started"));
        if !api.is_null() {
            let mut line = said(json!({"is_api_error_message": true}));
            line["error"] = api;
            drive.line(&line);
        }
        let step = drive.line(&result(more));
        match step.events.first() {
            Some(Event::TurnEnded { end, .. }) => end.clone(),
            other => panic!("{other:?}"),
        }
    };
    let reason = |api: Value, mut more: Value| {
        more["is_error"] = json!(true);
        match end(api, more.clone()) {
            TurnEnd::Failed { reason, .. } => reason,
            other => panic!("{more}: {other:?}"),
        }
    };
    let status = |status: u16| json!({"api_error_status": status});
    for (api, more, wanted) in [
        (
            Value::Null,
            json!({"terminal_reason": "blocking_limit"}),
            ContextFull,
        ),
        (
            Value::Null,
            json!({"terminal_reason": "rapid_refill_breaker", "api_error_status": 429}),
            ContextFull,
        ),
        (Value::Null, status(403), SignIn),
        (json!("oauth_org_not_allowed"), json!({}), SignIn),
        (json!("account_on_hold"), status(429), SignIn),
        (json!("billing_error"), json!({}), UsageLimit),
        (Value::Null, status(500), Server),
        (json!("server_error"), json!({}), Server),
        (
            Value::Null,
            json!({"api_error": "connection_failed"}),
            Network,
        ),
        // The pair a dropped connection really carries.
        (
            json!("server_error"),
            json!({"api_error": "connection_failed"}),
            Network,
        ),
        (Value::Null, status(418), Other),
    ] {
        assert_eq!(reason(api.clone(), more.clone()), wanted, "{api} {more}");
    }

    let text = "Reached maximum number of turns (2)";
    let more = json!({"is_error": true, "result": null, "errors": [text]});
    assert_eq!(end(Value::Null, more), failed(Other, text));
    let more = json!({"is_error": true, "result": "", "errors": [text]});
    assert_eq!(end(Value::Null, more), failed(Other, text));
    let more = json!({"is_error": true, "result": "\u{1b}[31m".to_owned() + &"y".repeat(5000)});
    let TurnEnd::Failed { message, .. } = end(Value::Null, more) else {
        panic!("not failed");
    };
    assert!(message.len() <= 4 * 1024 && message.starts_with('y'));
    let more = json!({"is_error": true, "terminal_reason": "aborted_streaming"});
    assert_eq!(end(Value::Null, more), TurnEnd::Interrupted);

    // Only the main conversation's error counts.
    let mut drive = given("one", self::text("hi"));
    drive.line(&life("one", "started"));
    let mut line = said(json!({"is_api_error_message": true, "parent_tool_use_id": "t"}));
    line["error"] = json!("rate_limit");
    drive.line(&line);
    let step = drive.line(&result(json!({"is_error": true})));
    assert_eq!(step.events[0], ended("g1-t1", failed(Other, "ok")));
}

#[test]
fn a_blocked_instruction_never_shows_its_words() {
    let lines = trace("e15_hook");
    let id = |n: u8| format!("0000000{n}-0000-4000-8000-00000000000{n}");
    let run = |content: ChatContent, told: bool| {
        let mut drive = given(&id(2), content);
        let mut events = Vec::new();
        for at in [20, 21, 22, 23] {
            if at == 22 && !told {
                continue;
            }
            events.extend(drive.line(&lines[at - 1]["msg"]).events);
            let saved = drive.adapter.save().state;
            assert!(!saved.contains("BLOCK me"), "{saved}");
        }
        assert!(!format!("{events:?}").contains("BLOCK me"), "{events:?}");
        // `init` also tells the permission mode of the trace.
        events.retain(|event| !matches!(event, Event::Reported(_)));
        events
    };
    let events = run(text("BLOCK me"), true);
    let reason = failed(FailReason::Other, "not this one");
    assert!(events.contains(&ended("g1-t1", reason)), "{events:?}");
    let events = run(text("BLOCK me"), false);
    let silent = failed(FailReason::Other, "이 지시는 훅이 막았습니다.");
    assert!(events.contains(&ended("g1-t1", silent)), "{events:?}");

    let events = run(slash("hello", "BLOCK me"), true);
    let blocked = notice(NoticeLevel::Warning, NoticeCode::Tool, "not this one");
    assert_eq!(
        events,
        [
            accepted(&id(2)),
            item("g1/n1", None, blocked),
            finished(&id(2))
        ]
    );

    // The whole recorded run, with the blocked steer into a turn that has spoken.
    let played = replay("e15_hook", None, &Play::default());
    let events: Vec<&Event> = played.all().collect();
    assert!(!format!("{events:?}").contains("BLOCK me"), "{events:?}");
    let reloaded = Play {
        reload: true,
        ..Play::default()
    };
    let reloaded = replay("e15_hook", None, &reloaded);
    assert_eq!(reloaded.events, played.events);
}

#[test]
fn the_reason_of_a_failure_comes_before_the_answer() {
    let mut drive = given("one", text("hi"));
    drive.line(&life("one", "started"));
    let reason = "Auto mode could not check some actions Claude tried, so they did not run: \
                  Bash. To run them, use another permission mode. [auto_mode_unchecked]";
    let step = drive.line(&result(json!({"is_error": true, "result": "ok",
        "errors": [reason], "terminal_reason": "completed"})));
    assert_eq!(
        step.events[0],
        ended("g1-t1", failed(FailReason::Other, reason))
    );
}

fn blocked_line(reason: Option<&str>) -> Value {
    let mut outcome = json!({"kind": "blocked_by_hook"});
    if let Some(reason) = reason {
        outcome["reason"] = json!(reason);
    }
    system("informational", json!({"prompt_submit_outcome": outcome}))
}

#[test]
fn only_the_result_says_that_a_hook_ended_the_turn() {
    let warned = |turn: &str, key: &str, reason: &str| {
        let body = notice(NoticeLevel::Warning, NoticeCode::Tool, reason);
        item(key, Some(turn), body)
    };
    // One of two that went in together is blocked, the other is answered.
    let mut drive = given("one", text("hi"));
    drive.command(steer("two", text("too")));
    drive.line(&life("one", "started"));
    drive.line(&life("two", "started"));
    drive.line(&blocked_line(Some("not this one")));
    let step = drive.line(&result(json!({})));
    assert_eq!(
        step.events,
        [
            warned("g1-t1", "g1-t1/n1", "not this one"),
            completed("g1-t1")
        ]
    );

    // A block with no turn and no command waiting is not carried into the next turn.
    for between in [true, false] {
        let mut drive = opened();
        drive.line(&blocked_line(Some("old")));
        if between {
            drive.line(&result(
                json!({"prompt_ending": {"kind": "blocked_by_hook"}}),
            ));
        }
        drive.line(&requesting(&[]));
        let step = drive.line(&result(json!({})));
        assert_eq!(step.events, [completed("g1-t1")], "{between}");
    }
}

#[test]
fn a_block_without_a_reason_is_still_told() {
    let fallback = "이 지시는 훅이 막았습니다.";
    let body = notice(NoticeLevel::Warning, NoticeCode::Tool, fallback);
    let mut drive = given("one", text("hi"));
    drive.line(&life("one", "started"));
    drive.line(&said(json!({})));
    let step = drive.line(&blocked_line(None));
    assert_eq!(step.events, [item("g1-t1/n1", Some("g1-t1"), body.clone())]);

    let mut drive = given("one", slash("hello", ""));
    drive.line(&life("one", "started"));
    drive.line(&blocked_line(None));
    let step = drive.line(&result(
        json!({"prompt_ending": {"kind": "blocked_by_hook"}}),
    ));
    assert_eq!(step.events, [item("g1/n1", None, body), finished("one")]);
}

#[test]
fn a_block_that_did_not_end_a_command_without_a_turn_is_told() {
    let mut drive = given("one", slash("hello", ""));
    drive.line(&life("one", "started"));
    drive.line(&blocked_line(Some("kept")));
    let step = drive.line(&result(json!({})));
    let body = notice(NoticeLevel::Warning, NoticeCode::Tool, "kept");
    // The command's own output follows.
    assert_eq!(step.events[0], item("g1/n1", None, body));
    assert!(matches!(&step.events[1], Event::Item(output) if output.key == "one/output"));
    assert_eq!(step.events[2..], [finished("one")]);
}

#[test]
fn a_block_of_a_command_is_told_when_another_turn_begins() {
    let reason = |turn: &str| {
        let body = notice(NoticeLevel::Warning, NoticeCode::Tool, "not this one");
        item("g1-t1/n1", Some(turn), body)
    };
    // Another instruction, or the model by itself.
    for second in [true, false] {
        let mut drive = given("one", slash("hello", ""));
        drive.line(&life("one", "started"));
        drive.line(&blocked_line(Some("not this one")));
        if second {
            drive.command(instruct("two", text("hi")));
            drive.line(&life("two", "started"));
        }
        drive.line(&requesting(&[]));
        let step = drive.line(&result(json!({})));
        assert_eq!(
            step.events,
            [reason("g1-t1"), completed("g1-t1")],
            "{second}"
        );
    }
}
