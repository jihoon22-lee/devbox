//! What a card shows. All lines are made up.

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
fn an_edit_that_reads_the_same_on_both_sides_is_not_allowed() {
    let edit = |old: &str, new: &str| {
        let mut talk = asked(&OpenCode);
        let input = json!({"path": "/a", "oldString": old, "newString": new});
        let call = json!({"toolCallId": "c", "name": "edit", "rawInput": input});
        let card = card(&ask(&mut talk, 0, call).events);
        let ChatAsk::Permission { files, .. } = &card.ask else {
            panic!("an approval");
        };
        (files[0].diff.clone(), card.complete)
    };
    // Only the line end differs: the comment would become a live command.
    let comment = "@@\n-#\n\\ No newline at end of text\n+#\n";
    assert_eq!(edit("#", "#\n"), (comment.into(), true));
    let crlf = "@@\n-a\\u{d}\n+a\n";
    assert_eq!(edit("a\r\n", "a\n"), (crlf.into(), true));
    // A written-out character and the character itself read the same.
    assert!(!edit("a\\u{d}", "a\r").1);
    assert!(!edit("x\ny\\u{202e}", "x\ny\u{202e}").1);
}
