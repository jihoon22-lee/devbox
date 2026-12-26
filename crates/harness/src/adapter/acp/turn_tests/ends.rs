//! How an instruction goes out and how its turn ends. All lines are made up.

use super::*;

#[test]
fn an_instruction_opens_its_turn_when_it_was_written() {
    let mut talk = opened(&Plain);
    let step = talk.give(instruct("i1", say("hi")));
    assert_eq!(step.events, []);
    let prompt = json!({
        "jsonrpc": "2.0",
        "id": talk.request()["id"],
        "method": "session/prompt",
        "params": {"sessionId": "n1", "prompt": [{"type": "text", "text": "hi"}]},
    });
    assert_eq!(talk.written.last(), Some(&prompt));
    let wrote = talk.give(Input::Wrote(step.writes[0].id));
    assert_eq!(wrote.events, [started("g1-t1")]);

    // Content that is told before `Wrote` opens the turn.
    let mut talk = opened(&Plain);
    let step = talk.give(instruct("i1", say("hi")));
    assert_eq!(
        update(&mut talk, answer("a", "x")),
        [started("g1-t1"), accepted("i1"), said("g1-t1/1", "x")]
    );
    assert_eq!(talk.give(Input::Wrote(step.writes[0].id)), Step::default());

    // A command is its name and what follows it.
    for (args, text) in [("", "/review"), ("the diff", "/review the diff")] {
        let mut talk = opened(&Plain);
        let command = ChatContent::Command {
            name: "review".into(),
            args: args.into(),
        };
        talk.feed(instruct("i1", command));
        assert_eq!(talk.request()["params"]["prompt"][0]["text"], text);
    }

    // After `Close` nothing is written.
    let mut talk = opened(&Plain);
    talk.feed(Input::Close);
    let step = talk.feed(instruct("i1", say("hi")));
    assert_eq!(step.writes, []);
    let returned = Event::Returned {
        instruction: "i1".into(),
    };
    assert_eq!(step.events, [returned]);
}

#[test]
fn an_instruction_without_a_sign_is_not_settled() {
    let mut talk = asked(&Plain);
    let step = talk.feed(Input::Ended {
        code: Some(1),
        signal: None,
    });
    assert_eq!(step.events, []);
}

#[test]
fn what_was_not_written_comes_back() {
    let mut talk = opened(&Plain);
    let step = talk.give(instruct("i1", say("hi")));
    let prompt = talk.request()["id"].clone();
    let lost = talk.give(Input::NotWritten(step.writes[0].id));
    let returned = Event::Returned {
        instruction: "i1".into(),
    };
    assert_eq!(lost.events, [returned]);
    assert_eq!(lost.writes, []);
    let late = json!({"id": prompt, "result": {"stopReason": "end_turn"}});
    assert_eq!(talk.line(&late), Step::default());
}

#[test]
fn every_error_of_an_instruction() {
    use FailReason::{ContextFull, Network, Other, Server, SignIn, UsageLimit};
    let fails = |part, error: Value| {
        let mut talk = asked(part);
        let id = talk.request()["id"].clone();
        talk.line(&json!({"id": id, "error": error})).events
    };
    let turned_down = |message: &str| Event::Refused {
        instruction: "i1".into(),
        message: message.into(),
    };
    let returned = || Event::Returned {
        instruction: "i1".into(),
    };
    let end = |reason, message: &str| ended("g1-t1", failed(reason, message));

    // It did not become part of the conversation.
    let busy = "session n1 already has an active ACP prompt";
    for (code, message) in [(-32602, "bad"), (-32603, busy)] {
        assert_eq!(
            fails(&OpenCode, json!({"code": code, "message": message})),
            [turned_down(message), end(Other, message)]
        );
    }
    let waits = "Can't add this prompt to session n1: it waits";
    for (code, message) in [(-32603, waits), (-32002, "gone")] {
        assert_eq!(
            fails(&Antigravity, json!({"code": code, "message": message})),
            [returned(), end(Other, message)]
        );
    }
    // It did, and its answer failed: sending it again would run it twice.
    for part in [&Plain as &'static dyn Part, &OpenCode, &Antigravity] {
        assert_eq!(
            fails(part, json!({"code": -32603, "message": "no"})),
            [accepted("i1"), end(Other, "no")]
        );
        assert_eq!(
            fails(part, json!({"code": -32000, "message": "who"})),
            [accepted("i1"), end(SignIn, "who")]
        );
    }
    let named = [
        ("auth", SignIn),
        ("provider.auth", SignIn),
        ("provider.quota", UsageLimit),
        ("provider.rate-limit", UsageLimit),
        ("provider.spend-limit", UsageLimit),
        ("provider.transport", Network),
        ("provider.timeout", Network),
        ("provider.connect", Network),
        ("provider.no-route", Network),
        ("provider.internal", Server),
        ("provider.invalid-output", Server),
        ("provider.error", Server),
        ("provider.unknown", Server),
        ("compaction.failed", ContextFull),
        ("provider.other", Other),
        ("", Other),
    ];
    for (name, reason) in named {
        let error = json!({"code": -32603, "message": "m", "data": {"errorName": name}});
        assert_eq!(
            fails(&OpenCode, error.clone()),
            [accepted("i1"), end(reason, "m")],
            "{name}"
        );
        // Only OpenCode says it so.
        assert_eq!(
            fails(&Antigravity, error),
            [accepted("i1"), end(Other, "m")]
        );
    }
    // A reply that says nothing.
    let mut talk = asked(&Plain);
    assert_eq!(
        talk.reply(json!({})).events,
        [accepted("i1"), end(Other, "도구의 답을 읽지 못했습니다.")]
    );
    // Once taken, what would turn it down only ends the turn.
    let mut talk = asked(&Antigravity);
    update(&mut talk, answer("a", "x"));
    assert_eq!(
        talk.error(-32002, "gone").events,
        [closed("g1-t1/1"), end(Other, "gone")]
    );
}

#[test]
fn every_stop_reason_has_its_end() {
    let other = |message| failed(FailReason::Other, message);
    let rows = [
        (json!("end_turn"), TurnEnd::Completed),
        (json!("cancelled"), TurnEnd::Interrupted),
        (
            json!("max_tokens"),
            other("답변이 길이 한도에서 끊겼습니다."),
        ),
        (json!("refusal"), other("모델이 답변을 거절했습니다.")),
        (
            json!("max_turn_requests"),
            other("모델을 부를 수 있는 횟수를 다 썼습니다."),
        ),
        (json!("tired"), other("도구가 턴을 tired(으)로 끝냈습니다.")),
        (json!(null), other("도구의 답을 읽지 못했습니다.")),
        (json!(7), other("도구의 답을 읽지 못했습니다.")),
    ];
    for (reason, end) in rows {
        let mut talk = asked(&Plain);
        let step = talk.reply(json!({"stopReason": reason}));
        assert_eq!(
            step.events,
            [accepted("i1"), ended("g1-t1", end)],
            "{reason}"
        );
    }
    for reply in [
        json!({"result": {"stopReason": "end_turn"}}),
        json!({"result": {}}),
        json!({"error": {"code": -32603, "message": "no"}}),
    ] {
        let mut talk = asked(&Plain);
        talk.feed(Input::Close);
        let mut reply = reply;
        reply["id"] = talk.request()["id"].clone();
        assert_eq!(
            talk.line(&reply).events,
            [accepted("i1"), ended("g1-t1", TurnEnd::Interrupted)]
        );
    }
}

/// The turn goes on while an instruction of it still waits.
#[test]
fn a_second_instruction_turned_down_does_not_end_the_turn() {
    let mut talk = asked(&Antigravity);
    let first = talk.request()["id"].clone();
    talk.feed(instruct("i2", say("more")));
    let step = talk.error(-32603, "Can't add this prompt");
    let returned = Event::Returned {
        instruction: "i2".into(),
    };
    assert_eq!(step.events, [returned]);
    let step = talk.line(&json!({"id": first, "result": {"stopReason": "end_turn"}}));
    assert_eq!(
        step.events,
        [accepted("i1"), ended("g1-t1", TurnEnd::Completed)]
    );
}

#[test]
fn an_error_told_as_an_answer_is_a_failure() {
    let told = "\n⚠ agent executor error: generating: Error 429, Message: slow down\n";
    let shown = "⚠ agent executor error: generating: Error 429, Message: slow down";
    let done = json!({"stopReason": "end_turn"});
    let reason = |text: &str| {
        let mut talk = asked(&Antigravity);
        update(&mut talk, answer("a", text));
        match talk.reply(done.clone()).events.pop() {
            Some(Event::TurnEnded {
                end: TurnEnd::Failed { reason, .. },
                ..
            }) => reason,
            event => panic!("{event:?}"),
        }
    };
    for (status, expected) in [
        ("Error 401", FailReason::SignIn),
        ("Error 403", FailReason::SignIn),
        ("Error 429", FailReason::UsageLimit),
        ("Error 500", FailReason::Server),
        ("Error 599", FailReason::Server),
        ("Error 404, then Error 401", FailReason::Other),
        ("Error", FailReason::Other),
    ] {
        assert_eq!(
            reason(&format!("⚠ agent executor error: x: {status}, y")),
            expected,
            "{status}"
        );
    }

    let failure = failed(FailReason::UsageLimit, shown);
    let mut talk = asked(&Antigravity);
    assert_eq!(update(&mut talk, answer("a", told)), [accepted("i1")]);
    assert_eq!(
        talk.reply(done.clone()).events,
        [ended("g1-t1", failure.clone())]
    );

    // In two pieces: the number comes with the second.
    let mut talk = asked(&Antigravity);
    let (start, rest) = told.split_at(told.find("Error 429").expect("a number"));
    assert_eq!(update(&mut talk, answer("a", start)), [accepted("i1")]);
    assert_eq!(update(&mut talk, answer("a", rest)), []);
    assert_eq!(talk.reply(done.clone()).events, [ended("g1-t1", failure)]);

    // Something else followed: it was not the end.
    let warning = notice(
        "g1-t1/1",
        false,
        NoticeLevel::Warning,
        NoticeCode::Tool,
        shown,
    );
    let mut talk = asked(&Antigravity);
    update(&mut talk, answer("a", told));
    assert_eq!(
        update(&mut talk, answer("b", "recovered")),
        [warning, said("g1-t1/2", "recovered")]
    );
    assert_eq!(
        talk.reply(done.clone()).events,
        [closed("g1-t1/2"), ended("g1-t1", TurnEnd::Completed)]
    );

    // As recorded against a mock: the stream of an answer fails, and the error comes under an id
    // of its own, with a reply that counts nothing.
    let mut talk = asked(&Antigravity);
    update(&mut talk, answer("step-19", "partial before error "));
    let error = "\n⚠ agent executor error: generating and executing: Error 500, Message: x\n";
    assert_eq!(
        update(&mut talk, answer("step-20", error)),
        [closed("g1-t1/1")]
    );
    assert_eq!(
        talk.reply(done.clone()).events,
        [ended("g1-t1", failed(FailReason::Server, error.trim()))]
    );

    // In the middle of an answer, and from another tool, it is an answer.
    let mut talk = asked(&Antigravity);
    update(&mut talk, answer("a", "I saw "));
    assert_eq!(
        update(&mut talk, answer("a", told)),
        [append("g1-t1/1", told)]
    );
    let mut talk = asked(&OpenCode);
    assert_eq!(
        update(&mut talk, answer("a", told)),
        [accepted("i1"), said("g1-t1/1", told.trim_start())]
    );
}

/// Content came first, so the tool took it, and then the write is told to have failed.
#[test]
fn a_taken_instruction_that_was_not_written_fails_its_turn() {
    let mut talk = opened(&Plain);
    let step = talk.give(instruct("i1", say("hi")));
    update(&mut talk, answer("a", "x"));
    let lost = talk.give(Input::NotWritten(step.writes[0].id));
    let end = failed(FailReason::Other, "지시를 도구에 보내지 못했습니다.");
    assert_eq!(lost.events, [closed("g1-t1/1"), ended("g1-t1", end)]);
    // The entry is gone: the next instruction has a turn of its own.
    talk.feed(instruct("i2", say("again")));
    let step = talk.reply(json!({"stopReason": "end_turn"}));
    assert_eq!(
        step.events,
        [accepted("i2"), ended("g1-t2", TurnEnd::Completed)]
    );
}

/// A blank piece says nothing, so it does not show that the error was not the end.
#[test]
fn a_blank_piece_leaves_a_kept_error() {
    let told = "⚠ agent executor error: Error 500";
    let think = chunk("agent_thought_chunk", "a", "");
    for blank in [answer("b", "\n"), answer("b", ""), think] {
        let mut talk = asked(&Antigravity);
        update(&mut talk, answer("a", told));
        assert_eq!(update(&mut talk, blank.clone()), [], "{blank}");
        let step = talk.reply(json!({"stopReason": "end_turn"}));
        let end = failed(FailReason::Server, told);
        assert_eq!(step.events, [ended("g1-t1", end)], "{blank}");
    }
}
