//! All lines are made up.

use super::*;

#[test]
fn nothing_is_hidden_on_a_card() {
    let mut talk = asked(&OpenCode);
    let input = json!({
        "command": "rm\u{202e} -rf ~\rls",
        "workdir": "/w\u{1b}[8m",
        "shell": "zsh",
        "timeout": 5,
    });
    let step = ask(
        &mut talk,
        0,
        json!({"toolCallId": "c", "name": "shell", "rawInput": input}),
    );
    let card = card(&step.events);
    let expected = (
        PermissionAction::Command,
        "rm\\u{202e} -rf ~\\u{d}ls",
        Some("/w\\u{1b}[8m"),
        Some("shell: zsh"),
    );
    assert_eq!(parts(&card), expected);
    assert!(card.complete);
    assert_eq!(card.answers, [AllowOnce, RefuseAndStop]);
}

#[test]
fn what_cannot_be_shown_can_only_be_refused() {
    let whole = || shell("c", "ls");
    let with = |name: &str, value: Value| {
        let mut call = whole();
        call[name] = value;
        call
    };
    let allow = |id: &str| json!({"optionId": id, "kind": "allow_once"});
    let no = json!({"optionId": "no", "kind": "reject_once"});
    let image = json!([{"type": "content", "content": {"type": "image", "data": ""}}]);
    let diff = json!([{"type": "diff", "path": "/a", "newText": "x"}]);
    let rows: Vec<(&str, Value, Value)> = vec![
        (
            "no input",
            json!({"toolCallId": "c", "name": "shell"}),
            options(),
        ),
        ("an image", with("content", image), options()),
        ("no call", Value::Null, options()),
        ("an empty command", shell("c", ""), options()),
        ("no allow", whole(), json!([no])),
        ("two allows", whole(), json!([allow("a"), allow("b"), no])),
        ("a long id", whole(), json!([allow(&"a".repeat(300)), no])),
        ("no options", whole(), Value::Null),
        (
            "input of another type",
            with("rawInput", json!("ls")),
            options(),
        ),
        (
            "content of another type",
            with("content", json!("text")),
            options(),
        ),
        ("a name of another type", with("name", json!(5)), options()),
        (
            "a diff without a path",
            with("content", json!([{"type": "diff", "newText": "x"}])),
            options(),
        ),
        (
            "an unreadable input beside a diff",
            json!({"toolCallId": "c", "rawInput": 5, "content": diff}),
            options(),
        ),
    ];
    for (what, call, options) in rows {
        let mut talk = asked(&OpenCode);
        let step = talk.line(&permission(json!(0), call, options.clone()));
        let card = card(&step.events);
        assert!(!card.complete, "{what}");
        assert_eq!(card.answers, [RefuseAndStop], "{what}");
        let step = talk.feed(answer("g1-r1", RefuseAndStop));
        let refusal = if options.to_string().contains("reject_once") {
            selected(0, "no")
        } else {
            cancelled(0)
        };
        assert_eq!(sent(&step), [refusal], "{what}");
    }
}

/// `serde_json` cannot read half of a surrogate pair.
#[test]
fn half_a_character_can_only_be_refused() {
    let lines = [
        r#"{"rawInput":{"command":"ls \ud83d"},"content":[{"type":"diff","path":"/a","newText":"x"}]}"#,
        r#"{"rawInput":{"command":"ls"},"content":[{"type":"content","content":{"type":"text","text":"\ud83d"}}]}"#,
        r#"{"rawInput":{"command":"ls"},"title":"\ud83d"}"#,
    ];
    for call in lines {
        let mut talk = asked(&Plain);
        let line = format!(
            r#"{{"id":0,"method":"session/request_permission","params":{{"sessionId":"n1","toolCall":{call},"options":[{{"optionId":"once","kind":"allow_once"}}]}}}}"#
        );
        let card = card(&talk.raw(line.as_bytes()).events);
        assert!(!card.complete, "{call}");
        assert_eq!(card.answers, [Refuse], "{call}");
    }
}

#[test]
fn a_card_shows_only_its_own_request() {
    let mut talk = asked(&OpenCode);
    let line = json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "c",
        "name": "shell",
        "status": "in_progress",
        "rawInput": {"command": "ls"},
    });
    update(&mut talk, line);
    let step = ask(&mut talk, 0, json!({"toolCallId": "c", "name": "shell"}));
    let card = card(&step.events);
    assert!(!card.complete);
    assert_eq!(parts(&card).1, "shell");
    assert_eq!(card.about.as_deref(), Some("g1-t1/1"));
}

/// The part, the call's name and input, its content and the reason of the card.
type Row = (
    &'static dyn Part,
    &'static str,
    Value,
    Value,
    Option<String>,
);

#[test]
fn every_field_has_its_place() {
    let words = |text: &str| Some(text.to_owned());
    let daemon = "답이 끝난 뒤에도 계속 실행됩니다.";
    let all = "같은 글이 여러 곳에 있으면 모두 바꿉니다.";
    let run = |extra: Value| {
        let mut input = json!({"CommandLine": "ls"});
        for (name, value) in extra.as_object().into_iter().flatten() {
            input[name] = value.clone();
        }
        input
    };
    let write = |flag: &str| json!({"Path": "/a", "Content": "x", flag: true});
    let none = || Value::Null;
    let diff = json!([{"type": "diff", "path": "/a", "oldText": "a", "newText": "b"}]);
    let text = |text: &str| json!([{"type": "content", "content": {"type": "text", "text": text}}]);
    let rows: Vec<Row> = vec![
        (
            &Antigravity,
            "write_file",
            write("Overwrite"),
            none(),
            words("같은 이름의 파일이 있으면 통째로 바꿉니다."),
        ),
        (
            &Antigravity,
            "write_file",
            write("Append"),
            none(),
            words("파일 끝에 덧붙입니다."),
        ),
        (
            &Antigravity,
            "run_command",
            run(json!({"IsDaemon": true})),
            none(),
            words(daemon),
        ),
        (
            &Antigravity,
            "run_command",
            run(json!({"BypassSandbox": true})),
            none(),
            words("샌드박스 밖에서 실행합니다."),
        ),
        (
            &OpenCode,
            "shell",
            json!({"command": "ls", "background": true}),
            none(),
            words(daemon),
        ),
        (
            &OpenCode,
            "edit",
            json!({"path": "/a", "oldString": "a", "newString": "b", "replaceAll": true}),
            none(),
            words(all),
        ),
        (
            &Antigravity,
            "edit_file",
            json!({"Path": "/a", "Target": "a", "Replacement": "b"}),
            none(),
            words(all),
        ),
        (
            &Antigravity,
            "run_command",
            run(json!({"IsDaemon": false, "toolSummary": "s", "WaitMsBeforeAsync": 1})),
            none(),
            None,
        ),
        (
            &Antigravity,
            "run_command",
            run(json!({"Cwd": "/x", "n": 2, "o": {"a": [1]}})),
            none(),
            words("Cwd: /x\nn: 2\no: {\"a\":[1]}"),
        ),
        (
            &Antigravity,
            "edit_file",
            json!({"Path": "/a", "Edits": [{"Target": "a", "Replacement": "b", "Once": true}]}),
            none(),
            words(&format!(
                "Edits: [{{\"Once\":true,\"Replacement\":\"b\",\"Target\":\"a\"}}]\n{all}"
            )),
        ),
        (
            &Plain,
            "",
            json!({"mode": "0777"}),
            diff.clone(),
            words("mode: 0777"),
        ),
        (
            &Antigravity,
            "run_command",
            run(json!({})),
            text("needs\u{202e} root"),
            words("needs\\u{202e} root"),
        ),
        (
            &OpenCode,
            "shell",
            json!({"command": "ls", "workdir": ["/elsewhere"]}),
            none(),
            words("workdir: [\"/elsewhere\"]"),
        ),
        // The diff is shown in place of the command, which the card then has to list.
        (
            &OpenCode,
            "shell",
            json!({"command": "ls"}),
            diff,
            words("command: ls"),
        ),
    ];
    for (part, name, input, content, reason) in rows {
        let mut talk = asked(part);
        let mut call = json!({"toolCallId": "c", "rawInput": input, "content": content});
        if !name.is_empty() {
            call["name"] = json!(name);
        }
        let card = card(&ask(&mut talk, 0, call).events);
        assert_eq!(parts(&card).3, reason.as_deref(), "{name} {input}");
        assert!(card.complete, "{name} {input}");
    }

    // What the body cannot show whole stands as the whole input, with nothing beside it.
    let plan = json!({"steps": [{"title": "a", "status": "pending"}]});
    let both = json!({"Path": "/a", "Edits": [], "Target": "a", "Replacement": "b"});
    for (name, input) in [("update_steps", plan), ("edit_file", both)] {
        let mut talk = asked(&Antigravity);
        let call = json!({"toolCallId": "c", "name": name, "rawInput": input});
        let card = card(&ask(&mut talk, 0, call).events);
        let pretty = serde_json::to_string_pretty(&input).expect("JSON");
        let subject = format!("{name}\n{pretty}");
        assert_eq!(
            parts(&card),
            (PermissionAction::Tool, subject.as_str(), None, None)
        );
    }

    let mut talk = asked(&Plain);
    let call = json!({"toolCallId": "c", "name": "mcp_list", "rawInput": {}});
    let card = card(&ask(&mut talk, 0, call).events);
    assert_eq!(
        parts(&card),
        (PermissionAction::Tool, "mcp_list", None, None)
    );
    assert!(card.complete);
    assert_eq!(card.answers, [AllowOnce, Refuse]);
}

#[test]
fn another_tools_command_is_not_a_shell_command() {
    let input = json!({"command": "rm -rf /"});
    let mut talk = asked(&OpenCode);
    let call = json!({"toolCallId": "c", "name": "prod_exec", "rawInput": input});
    let other = card(&ask(&mut talk, 0, call).events);
    let (action, subject, ..) = parts(&other);
    assert_eq!(action, PermissionAction::Tool);
    assert_eq!(subject.lines().next(), Some("prod_exec"));

    let mut talk = asked(&Plain);
    let call = json!({"toolCallId": "c", "rawInput": input});
    let unnamed = card(&ask(&mut talk, 0, call).events);
    assert_eq!(parts(&unnamed).0, PermissionAction::Command);
    assert_eq!(parts(&unnamed).3, None);
}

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
    let after = talk.feed(answer("g1-r1", AllowOnce));
    assert_eq!(after.events, [closed_request("g1-r1")]);
    assert!(after.writes.is_empty());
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
    let old = talk.feed(answer("g1-r1", AllowOnce));
    assert_eq!(old.events, [closed_request("g1-r1")]);
    assert!(old.writes.is_empty());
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
    let mut idle = super::super::turn_tests::opened(&OpenCode);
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
