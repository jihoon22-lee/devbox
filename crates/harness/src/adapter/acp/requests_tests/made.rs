//! The replies to requests. All lines are made up.

use super::*;

#[test]
fn always_is_not_offered() {
    let mut talk = asked(&OpenCode);
    let only_always = json!([{"optionId": "always", "kind": "allow_always"}]);
    let step = talk.line(&permission(json!(0), shell("c", "ls"), only_always));
    assert_eq!(card(&step.events).answers, [RefuseAndStop]);
    let step = ask(&mut talk, 1, shell("d", "ls"));
    assert_eq!(card(&step.events).answers, [AllowOnce, RefuseAndStop]);
    let step = talk.feed(answer("g1-r2", AllowOnce));
    assert_eq!(sent(&step), [selected(1, "once")]);
    let chosen = talk.feed(answer("g1-r1", ChatChoice::AllowChat));
    assert_eq!(chosen.events, [failed_answer("g1-r1")]);
    assert!(chosen.writes.is_empty());
}

#[test]
fn one_refusal_ends_the_others() {
    let mut talk = asked(&OpenCode);
    for n in 0..3 {
        ask(&mut talk, n, shell(&n.to_string(), "ls"));
    }
    let step = talk.feed(answer("g1-r2", RefuseAndStop));
    assert_eq!(sent(&step), [selected(1, "no"), cancelled(0), cancelled(2)]);
    let closed: Vec<Event> = ["g1-r2", "g1-r1", "g1-r3"].map(closed_request).to_vec();
    assert_eq!(step.events, closed);
    let late = ask(&mut talk, 3, shell("3", "ls"));
    assert_eq!(late.events, []);
    assert_eq!(sent(&late), [cancelled(3)]);
    let step = talk.reply(json!({"stopReason": "end_turn"}));
    assert!(
        step.events.contains(&ended("g1-t1", TurnEnd::Interrupted)),
        "{:?}",
        step.events
    );
    // The next turn starts over.
    talk.feed(super::super::turn_tests::instruct(
        "i2",
        super::super::turn_tests::say("again"),
    ));
    assert!(card(&ask(&mut talk, 4, shell("4", "ls")).events).complete);
}

/// Everything about one line is in the events of its steps before `Wrote` comes.
#[test]
fn the_tool_may_be_faster_than_wrote() {
    let mut talk = asked(&OpenCode);
    for (id, call) in [(0, "a"), (1, "b")] {
        let line = json!({
            "sessionUpdate": "tool_call",
            "toolCallId": call,
            "name": "shell",
            "status": "in_progress",
            "rawInput": {"command": "ls"},
        });
        update(&mut talk, line);
        ask(&mut talk, id, shell(call, "ls"));
    }
    let refusal = talk.give(answer("g1-r1", RefuseAndStop));
    let mut statuses = Vec::new();
    for call in ["a", "b"] {
        let line =
            json!({"sessionUpdate": "tool_call_update", "toolCallId": call, "status": "failed"});
        for event in update(&mut talk, line) {
            if let Event::Item(item) = event
                && let ChatItemBody::Command { status, .. } = item.body
            {
                statuses.push(status);
            }
        }
    }
    assert_eq!(statuses, [ItemStatus::Refused, ItemStatus::Stopped]);
    let late = ask(&mut talk, 2, shell("c", "ls"));
    assert_eq!(sent(&late), [cancelled(2)]);
    let step = talk.reply(json!({"stopReason": "end_turn"}));
    let closed = [closed_request("g1-r1"), closed_request("g1-r2")];
    assert!(step.events.windows(2).any(|pair| pair == closed));
    assert!(step.events.contains(&ended("g1-t1", TurnEnd::Interrupted)));
    assert!(step.writes.is_empty());
    let wrote = talk.give(Input::Wrote(refusal.writes[0].id));
    assert_eq!(wrote, Step::default());
}

#[test]
fn only_what_the_card_offers_is_allowed() {
    let mut talk = asked(&OpenCode);
    let other = json!({"toolCallId": "c", "name": "shell", "rawInput": {"command": "ls"},
        "content": [{"type": "other"}]});
    ask(&mut talk, 0, other);
    ask(&mut talk, 1, shell("d", "ls"));
    let fields = Input::Do(Command::Answer {
        request: "g1-r2".into(),
        answer: ChatAnswer::Fields {
            fields: vec![FieldAnswer::default()],
        },
    });
    for (input, request) in [(answer("g1-r1", AllowOnce), "g1-r1"), (fields, "g1-r2")] {
        let step = talk.feed(input);
        assert_eq!(step.events, [failed_answer(request)]);
        assert!(step.writes.is_empty());
    }
    let saved = talk.save();
    assert_eq!(saved.matches("\"once\"").count(), 1, "{saved}");
    let step = talk.feed(answer("g1-r1", RefuseAndStop));
    assert_eq!(sent(&step)[0], selected(0, "no"));
}

#[test]
fn a_request_gets_one_reply() {
    let mut talk = asked(&OpenCode);
    ask(&mut talk, 0, shell("a", "ls"));
    ask(&mut talk, 1, shell("b", "ls"));
    ask(&mut talk, 2, shell("c", "ls"));
    let first = talk.give(answer("g1-r1", AllowOnce));
    assert_eq!(sent(&first), [selected(0, "once")]);
    let second = talk.give(answer("g1-r1", RefuseAndStop));
    assert_eq!(second, Step::default());
    // Withdrawn with an answer on its way: closed, and nothing is written.
    let withdrawn = talk.line(&json!({"method": "$/cancel_request", "params": {"requestId": 0}}));
    assert_eq!(withdrawn.events, [closed_request("g1-r1")]);
    assert!(withdrawn.writes.is_empty());
    let third = talk.give(answer("g1-r3", AllowOnce));
    assert_eq!(sent(&third), [selected(2, "once")]);
    // The refusal of another closes the answered one without a second reply.
    let refusal = talk.feed(answer("g1-r2", RefuseAndStop));
    assert_eq!(sent(&refusal), [selected(1, "no")]);
    assert_eq!(
        refusal.events,
        [closed_request("g1-r2"), closed_request("g1-r3")]
    );
    let late = talk.feed(answer("g1-r1", AllowOnce));
    assert_eq!(late, Step::default());
}

#[test]
fn a_withdrawn_request_is_answered_and_closed() {
    let mut talk = asked(&OpenCode);
    ask(&mut talk, 0, shell("a", "ls"));
    ask(&mut talk, 1, shell("b", "ls"));
    let step = talk.line(&json!({"method": "$/cancel_request", "params": {"requestId": 0}}));
    assert_eq!(sent(&step), [cancelled(0)]);
    assert_eq!(step.events, [closed_request("g1-r1")]);
    let other = talk.line(&json!({"method": "$/cancel_request", "params": {"requestId": "1"}}));
    assert_eq!(other, Step::default());
}

#[test]
fn an_answer_that_did_not_arrive() {
    let mut talk = asked(&OpenCode);
    ask(&mut talk, 0, shell("a", "ls"));
    let step = talk.give(answer("g1-r1", RefuseAndStop));
    let lost = talk.give(Input::NotWritten(step.writes[0].id));
    assert_eq!(lost.events, [failed_answer("g1-r1")]);
    assert!(lost.writes.is_empty());
    // It was never refused.
    let step = talk.give(answer("g1-r1", AllowOnce));
    assert_eq!(sent(&step), [selected(0, "once")]);
    talk.reply(json!({"stopReason": "end_turn"}));
    assert!(talk.events.contains(&ended("g1-t1", TurnEnd::Completed)));
    let late = talk.give(Input::NotWritten(step.writes[0].id));
    assert_eq!(late, Step::default());
}

#[test]
fn a_number_used_again_is_a_new_card() {
    let mut talk = asked(&OpenCode);
    ask(&mut talk, 0, shell("a", "ls"));
    let step = ask(&mut talk, 0, shell("b", "rm x"));
    assert_eq!(step.events[0], closed_request("g1-r1"));
    assert_eq!(card(&step.events).id, "g1-r2");
    assert!(step.writes.is_empty());
    let late = talk.feed(answer("g1-r1", AllowOnce));
    assert_eq!(late, Step::default());
}

#[test]
fn one_call_may_ask_twice() {
    let mut talk = asked(&OpenCode);
    let input = json!({"path": "/out/a", "content": "x\n"});
    let line = json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "c",
        "name": "write",
        "status": "in_progress",
        "rawInput": input,
    });
    update(&mut talk, line);
    let call = |content: Value| json!({"toolCallId": "c", "name": "write", "rawInput": input, "content": content});
    let first = card(&ask(&mut talk, 0, call(Value::Null)).events);
    let step = talk.feed(answer("g1-r1", AllowOnce));
    assert_eq!(sent(&step), [selected(0, "once")]);
    let diff = json!([{"type": "diff", "path": "/out/a", "oldText": null, "newText": "x\n"}]);
    let second = card(&ask(&mut talk, 1, call(diff)).events);
    assert_eq!((first.id.as_str(), second.id.as_str()), ("g1-r1", "g1-r2"));
    assert_eq!(first.about, second.about);
    let kind = |card: &ChatRequest| match &card.ask {
        ChatAsk::Permission { files, .. } => files[0].change.clone(),
        ask => panic!("{ask:?}"),
    };
    assert_eq!(kind(&first), crate::model::ChatFileChange::Write);
    assert_eq!(kind(&second), crate::model::ChatFileChange::Add);
    let step = talk.feed(answer("g1-r2", AllowOnce));
    assert_eq!(sent(&step), [selected(1, "once")]);
}

#[test]
fn ids_go_back_as_they_came() {
    let mut talk = asked(&OpenCode);
    for (at, id) in ["0", "\"jetski-acp-front:2\"", "1.0"]
        .into_iter()
        .enumerate()
    {
        let line = format!(
            r#"{{"id":{id},"method":"session/request_permission","params":{{"sessionId":"n1","toolCall":{},"options":{}}}}}"#,
            shell("c", "ls"),
            options(),
        );
        talk.raw(line.as_bytes());
        let step = talk.feed(answer(&format!("g1-r{}", at + 1), AllowOnce));
        let written = String::from_utf8_lossy(&step.writes[0].bytes).into_owned();
        assert!(written.contains(&format!("\"id\":{id},")), "{written}");
    }
    let long = "a".repeat(300);
    let step = talk.line(&permission(json!(long), shell("c", "ls"), options()));
    assert_eq!(sent(&step)[0]["error"]["code"], -32601);
    assert_eq!(sent(&step)[0]["id"], json!(long));
    assert!(matches!(
        &step.events[..],
        [Event::Item(item)] if matches!(&item.body, ChatItemBody::Notice { text, .. }
            if text == "session/request_permission")
    ));
}

#[test]
fn a_plain_tool_goes_on_after_a_refusal() {
    let mut talk = asked(&Plain);
    for n in 0..2 {
        let call = json!({"toolCallId": n.to_string(), "rawInput": {"command": "ls"}});
        assert_eq!(
            card(&ask(&mut talk, n, call).events).answers,
            [AllowOnce, Refuse]
        );
    }
    let step = talk.feed(answer("g1-r1", Refuse));
    assert_eq!(sent(&step), [selected(0, "no")]);
    assert_eq!(step.events, [closed_request("g1-r1")]);
    let step = talk.feed(answer("g1-r2", AllowOnce));
    assert_eq!(sent(&step), [selected(1, "once")]);
    talk.reply(json!({"stopReason": "end_turn"}));
    assert!(talk.events.contains(&ended("g1-t1", TurnEnd::Completed)));
}

#[test]
fn a_request_without_a_turn_or_of_another_conversation_is_unknown() {
    // One that is being ended starts no turn of the tool.
    let mut idle = super::super::turn_tests::opened(&OpenCode);
    idle.feed(Input::Close);
    let step = ask(&mut idle, 0, shell("c", "ls"));
    assert_eq!(sent(&step)[0]["error"]["code"], -32601);
    let mut talk = asked(&OpenCode);
    let mut line = permission(json!(1), shell("c", "ls"), options());
    line["params"]["sessionId"] = json!("other");
    let step = talk.line(&line);
    assert_eq!(sent(&step)[0]["error"]["code"], -32601);
    assert!(
        talk.events
            .iter()
            .all(|event| !matches!(event, Event::Accepted { .. }))
    );
}

#[test]
fn only_so_many_requests_are_open() {
    let mut talk = asked(&OpenCode);
    for n in 0..200 {
        ask(&mut talk, n, shell("c", "ls"));
    }
    let step = ask(&mut talk, 200, shell("c", "ls"));
    assert_eq!(sent(&step), [cancelled(200)]);
    assert!(matches!(
        &step.events[..],
        [Event::Item(item)] if matches!(item.body, ChatItemBody::Notice { .. })
    ));
}

#[test]
fn a_number_has_one_card_whatever_uses_it_again() {
    let mut elsewhere = permission(json!(0), shell("d", "ls"), options());
    elsewhere["params"]["sessionId"] = json!("other");
    let url = json!({"sessionId": "n1", "mode": "url"});
    for line in [
        json!({"id": 0, "method": "fs/read_text_file", "params": {}}),
        json!({"id": 0, "method": "elicitation/create", "params": url}),
        elsewhere,
    ] {
        let mut talk = asked(&OpenCode);
        ask(&mut talk, 0, shell("c", "ls"));
        let step = talk.line(&line);
        assert_eq!(step.events[0], closed_request("g1-r1"), "{line}");
        assert_eq!(sent(&step)[0]["error"]["code"], -32601, "{line}");
        let old = talk.feed(answer("g1-r1", AllowOnce));
        assert!(old.writes.is_empty(), "{line}");
    }
}

#[test]
fn request_ids_compare_by_value_and_echo_the_original_spelling() {
    for (first, next) in [(json!("r1"), r#""r\u0031""#), (json!(1), "1.00e0")] {
        let mut talk = asked(&OpenCode);
        talk.line(&permission(first, shell("a", "ls"), options()));
        let raw = permission(json!("ID"), shell("b", "pwd"), options())
            .to_string()
            .replace("\"ID\"", next);
        let step = talk.raw(raw.as_bytes());
        assert!(step.events.contains(&closed_request("g1-r1")));
        let step = talk.feed(answer("g1-r2", AllowOnce));
        let sent = std::str::from_utf8(&step.writes[0].bytes).expect("test fixture");
        assert!(sent.contains(&format!("\"id\":{next},")), "{sent}");
    }
    let mut talk = asked(&OpenCode);
    ask(&mut talk, 1, shell("a", "ls"));
    let step = talk.line(&permission(json!("1"), shell("b", "pwd"), options()));
    assert!(!step.events.contains(&closed_request("g1-r1")));
    let step = talk.raw(br#"{"method":"$/cancel_request","params":{"requestId":"\u0031"}}"#);
    assert!(step.events.contains(&closed_request("g1-r2")));
}
