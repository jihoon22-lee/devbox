//! What each request puts on its card, and how far "always" reaches.

use super::*;

#[test]
fn every_request_gives_this_card() {
    use PermissionAction::{Access, Command as Run, Files, Tool};
    struct Row {
        name: &'static str,
        input: Value,
        more: Value,
        action: PermissionAction,
        subject: &'static str,
        files: Vec<ChatFile>,
        reason: Option<String>,
        /// The rule of "always", when there is that button.
        rule: Option<Value>,
    }
    let rows = [
        Row {
            name: "Bash",
            input: json!({"command": "git push", "description": "d", "timeout": 5}),
            more: json!({"permission_suggestions":
                [adds(json!([{"toolName": "Bash", "ruleContent": "git push *"}]))]}),
            action: Run,
            subject: "git push",
            files: Vec::new(),
            reason: Some(KEEP_COMMAND.into()),
            rule: Some(json!({"toolName": "Bash", "ruleContent": "git push"})),
        },
        Row {
            name: "Write",
            input: json!({"file_path": "/w/a", "content": "x\n"}),
            more: json!({}),
            action: Files,
            subject: "",
            files: file("/w/a", ChatFileChange::Write, "@@ -0,0 +1,1 @@\n+x\n"),
            reason: Some(format!("{WRITES_ALL}\n{KEEP_EDIT}")),
            rule: Some(json!({"toolName": "Edit", "ruleContent": "//w/a"})),
        },
        Row {
            name: "Edit",
            input: json!({"file_path": "/w/a", "old_string": "a\r\n", "new_string": "a\n"}),
            more: json!({"decision_reason": "outside", "decision_reason_type": "workingDir",
                "blocked_path": "/real/a"}),
            action: Files,
            subject: "",
            files: file("/w/a", ChatFileChange::Edit, "-a\\u{d}\n+a\n"),
            reason: Some(format!("{PART}\noutside\n경로: /real/a\n{KEEP_EDIT}")),
            rule: Some(json!({"toolName": "Edit", "ruleContent": "//w/a"})),
        },
        Row {
            name: "NotebookEdit",
            input: json!({"notebook_path": "/w/n", "new_source": "p", "edit_mode": "insert"}),
            more: json!({"blocked_path": "/w/n"}),
            action: Files,
            subject: "",
            files: file("/w/n", ChatFileChange::Edit, "+p\n"),
            reason: Some(format!("이 셀 뒤에 새 셀을 넣습니다.\n{KEEP_EDIT}")),
            rule: Some(json!({"toolName": "Edit", "ruleContent": "//w/n"})),
        },
        Row {
            name: "Read",
            input: json!({"file_path": "/w/a", "limit": 10}),
            more: json!({"permission_suggestions":
                [adds(json!([{"toolName": "Read", "ruleContent": "//w/**"}]))]}),
            action: Access,
            subject: "/w/a",
            files: Vec::new(),
            reason: Some(format!("limit: 10\n{KEEP_READ}")),
            rule: Some(json!({"toolName": "Read", "ruleContent": "//w/a"})),
        },
        Row {
            name: "WebFetch",
            input: json!({"url": "http://good@evil/x"}),
            more: json!({"permission_suggestions":
                [adds(json!([{"toolName": "WebFetch", "ruleContent": "domain:evil"}]))]}),
            action: Access,
            subject: "evil\nhttp://good@evil/x",
            files: Vec::new(),
            reason: Some("계속 허용하면 이 대화에서 evil의 모든 주소를 묻지 않고 읽습니다.".into()),
            rule: Some(json!({"toolName": "WebFetch", "ruleContent": "domain:evil"})),
        },
        Row {
            name: "mcp__s_v__t",
            input: json!({"b": 1, "a": "x"}),
            more: json!({"mcp_server": {"name": "s v"}, "description": "no"}),
            action: Tool,
            subject: "s v · t\n{\n  \"a\": \"x\",\n  \"b\": 1\n}",
            files: Vec::new(),
            reason: Some(
                "계속 허용하면 이 대화에서 이 도구를 어떤 입력으로든 묻지 않고 씁니다.".into(),
            ),
            rule: Some(json!({"toolName": "mcp__s_v__t"})),
        },
        Row {
            name: "Skill",
            input: json!({"skill": "s"}),
            more: json!({"description": "what the skill does", "decision_reason": "why"}),
            action: Tool,
            subject: "Skill\n{\n  \"skill\": \"s\"\n}",
            files: Vec::new(),
            reason: Some("why\nwhat the skill does".into()),
            rule: None,
        },
    ];
    for row in rows {
        let mut drive = working();
        drive.line(&uses("t", row.name, row.input.clone()));
        let mut more = row.more;
        more["tool_use_id"] = json!("t");
        let step = drive.line(&asks("r", row.name, row.input, more));
        let wanted = ChatRequest {
            id: "g1-r".into(),
            requester: None,
            about: Some("g1-t1/t".into()),
            ask: ChatAsk::Permission {
                action: row.action,
                subject: row.subject.into(),
                folder: None,
                files: row.files,
                reason: row.reason,
            },
            answers: match row.rule {
                Some(_) => ALL.to_vec(),
                None => ONCE.to_vec(),
            },
            options: Vec::new(),
            complete: true,
            state: RequestState::Open,
        };
        let item = Event::Item(ItemUpdate {
            key: "g1-r".into(),
            turn: Some("g1-t1".into()),
            open: true,
            body: ChatItemBody::Request(Box::new(wanted)),
        });
        assert_eq!(step.events, [item], "{}", row.name);
        assert_eq!(sent(&step), Vec::<Value>::new());

        let (choice, response) = match row.rule {
            Some(rule) => (
                ChatChoice::AllowChat,
                json!({"behavior": "allow", "updatedPermissions": [{"type": "addRules",
                    "rules": [rule], "behavior": "allow", "destination": "session"}]}),
            ),
            None => (ChatChoice::AllowOnce, json!({"behavior": "allow"})),
        };
        let step = drive.command(answer("g1-r", choice));
        assert_eq!(sent(&step), [responds("r", response)], "{}", row.name);
    }

    let mut drive = working();
    for (id, choice, wanted) in [
        (
            "a",
            ChatChoice::AllowOnce,
            responds("a", json!({"behavior": "allow"})),
        ),
        ("b", ChatChoice::Refuse, refusal("b")),
    ] {
        drive.line(&asks(id, "Bash", json!({"command": "ls"}), json!({})));
        let step = drive.command(answer(&format!("g1-{id}"), choice));
        assert_eq!(sent(&step), [wanted]);
    }
    // A choice the card does not have is not written.
    drive.line(&asks("c", "Bash", json!({"command": "ls"}), json!({})));
    for choice in [ChatChoice::AllowChat, ChatChoice::Accept] {
        let step = drive.command(answer("g1-c", choice));
        let failed = Event::AnswerFailed {
            request: "g1-c".into(),
        };
        assert_eq!((step.writes.len(), step.events), (0, vec![failed]));
    }
}

#[test]
fn always_allowing_covers_only_what_was_shown() {
    let rules =
        |tool: &str, content: &str| adds(json!([{"toolName": tool, "ruleContent": content}]));
    let bash = |command: &str| {
        let suggestions = json!([rules("Bash", "x")]);
        (
            "Bash",
            json!({"command": command}),
            json!({"permission_suggestions": suggestions}),
        )
    };
    let with = |command: &str, suggestions: Value| {
        (
            "Bash",
            json!({"command": command}),
            json!({"permission_suggestions": suggestions}),
        )
    };
    let edit =
        |path: &str, more: Value| ("Write", json!({"file_path": path, "content": "x"}), more);
    let reason = |kind: &str| json!({"decision_reason_type": kind});
    let mut suppressed = bash("ls");
    suppressed.2["suppress_always_allow_rule"] = json!(true);
    let mut interactive = bash("ls");
    interactive.2["requires_user_interaction"] = json!(true);
    let domain = json!([rules("WebFetch", "domain:h")]);
    let table = [
        (
            with("git push", json!([rules("Bash", "git push *")])),
            Some(("Bash", Some("git push"))),
        ),
        (bash("ls *.txt"), None),
        (
            with(
                "echo a > b",
                json!([rules("Bash", "echo a *"), {"type": "addDirectories",
                    "directories": ["/w"], "destination": "session"}]),
            ),
            None,
        ),
        (
            with(
                "touch \"$(date)\"",
                json!([{"type": "setMode", "mode": "acceptEdits", "destination": "session"}]),
            ),
            None,
        ),
        (with("ls", json!([])), None),
        (("Bash", json!({"command": "ls"}), json!({})), None),
        (
            with(
                "cat /x",
                json!([rules("Bash", "cat /x"), rules("Read", "//x/**")]),
            ),
            None,
        ),
        // What cannot be read is not passed over.
        (with("ls", json!([rules("Bash", "ls"), 1])), None),
        (
            with("ls", json!([adds(json!([{"toolName": "Bash"}, 1]))])),
            None,
        ),
        (suppressed, None),
        (interactive, None),
        (
            edit("/w/a.txt", json!({})),
            Some(("Edit", Some("//w/a.txt"))),
        ),
        (edit("/w/a[1].txt", json!({})), None),
        (edit("a.txt", json!({})), None),
        (edit("/w/a.txt", reason("safetyCheck")), None),
        (edit("/w/a.txt", reason("mode")), None),
        (edit("/w/a.txt", reason("hook")), None),
        (
            (
                "WebFetch",
                json!({"url": "http://h/"}),
                json!({"permission_suggestions": domain}),
            ),
            Some(("WebFetch", Some("domain:h"))),
        ),
        (("WebFetch", json!({"url": "http://h/"}), json!({})), None),
        // It would be a rule for more than one domain.
        (
            (
                "WebFetch",
                json!({"url": "http://*.h/"}),
                json!({"permission_suggestions": [rules("WebFetch", "domain:*.h")]}),
            ),
            None,
        ),
        (
            (
                "WebFetch",
                json!({"url": "http://h/"}),
                json!({"permission_suggestions": domain, "decision_reason_type": "rule"}),
            ),
            None,
        ),
        (
            ("mcp__s__t", json!({}), json!({})),
            Some(("mcp__s__t", None)),
        ),
        (("mcp__s__t", json!({}), reason("rule")), None),
        (("Skill", json!({}), json!({})), None),
        (("Agent", json!({}), json!({})), None),
    ];
    for ((tool, input, more), rule) in table {
        let what = format!("{tool} {input} {more}");
        let mut drive = working();
        let card = card(&drive.line(&asks("a", tool, input, more)));
        let wanted: &[ChatChoice] = if rule.is_some() { &ALL } else { &ONCE };
        assert_eq!(card.answers, wanted, "{what}");
        let Some((name, content)) = rule else {
            continue;
        };
        let step = drive.command(answer("g1-a", ChatChoice::AllowChat));
        let mut wanted = json!({"toolName": name});
        if let Some(content) = content {
            wanted["ruleContent"] = json!(content);
        }
        let given = &sent(&step)[0]["response"]["response"]["updatedPermissions"][0];
        assert_eq!(given["rules"], json!([wanted]), "{what}");
        assert_eq!(given["destination"], "session");
    }
}

#[test]
fn every_field_of_the_input_is_shown() {
    let reason = |tool: &str, input: Value| {
        let mut drive = working();
        let card = card(&drive.line(&asks("a", tool, input, json!({}))));
        permission(&card).2.unwrap_or_default().to_owned()
    };
    let empty = reason("Write", json!({"file_path": "f", "content": ""}));
    assert_eq!(
        empty,
        "이 파일을 빈 파일로 만듭니다. 이미 있던 내용은 남지 않습니다."
    );

    let odd = reason(
        "Bash",
        json!({"command": "a", "dangerouslyDisableSandbox": true, "new_field": [1],
            "run_in_background": true}),
    );
    assert_eq!(
        odd,
        "dangerouslyDisableSandbox: true\nnew_field: [1]\n배경에서 실행합니다."
    );
    let quiet = json!({"command": "a", "run_in_background": false, "description": "d",
        "timeout": 1});
    assert_eq!(reason("Bash", quiet), "");

    let all = json!({"file_path": "f", "old_string": "a", "new_string": "b",
        "replace_all": true});
    assert_eq!(
        reason("Edit", all),
        format!("{PART}\n같은 글을 모두 바꿉니다.")
    );
    let delete = json!({"notebook_path": "f", "edit_mode": "delete", "cell_id": "c"});
    assert_eq!(
        reason("NotebookEdit", delete),
        "cell_id: \"c\"\n이 셀을 지웁니다."
    );
    // What the card does not show elsewhere is listed, whatever its name.
    let hidden = json!({"notebook_path": "f", "edit_mode": "delete", "new_source": "s"});
    assert_eq!(
        reason("NotebookEdit", hidden),
        "이 셀을 지웁니다.\nnew_source: \"s\""
    );
    let wrong = json!({"command": 1, "replace_all": "yes"});
    assert_eq!(reason("Bash", wrong), "command: 1\nreplace_all: \"yes\"");
}

#[test]
fn what_cannot_be_shown_can_only_be_refused() {
    let long = "a".repeat(64 * 1024 + 1);
    let table = [
        (None, json!({"command": "a"})),
        (Some("Bash"), json!("a")),
        (Some("Bash"), json!({})),
        (Some("Bash"), json!({"command": 1})),
        (Some("Write"), json!({"content": "x"})),
        (Some("Write"), json!({"file_path": "/f"})),
        (Some("Edit"), json!({"file_path": "/f", "new_string": "b"})),
        (Some("Edit"), json!({"file_path": "/f", "old_string": "a"})),
        (Some("NotebookEdit"), json!({"new_source": "b"})),
        (
            Some("NotebookEdit"),
            json!({"notebook_path":"f","edit_mode":"delete","cell_id":"c"}),
        ),
        (Some("NotebookEdit"), json!({"notebook_path": "/f"})),
        (Some("Read"), json!({})),
        (Some("WebFetch"), json!({"prompt": "p"})),
        (Some("mcp__s__t"), json!([1])),
        (Some("Bash"), json!({"command": long})),
    ];
    for (tool, input) in table {
        let mut drive = working();
        let mut line = asks("a", tool.unwrap_or_default(), input.clone(), json!({}));
        if tool.is_none() {
            line["request"]
                .as_object_mut()
                .expect("an object")
                .remove("tool_name");
        }
        let mut body = ChatItemBody::Request(Box::new(card(&drive.line(&line))));
        body.bound();
        let ChatItemBody::Request(card) = body else {
            panic!("a request");
        };
        assert!(!card.complete, "{tool:?} {input}");
        assert_eq!(card.answers, NO, "{tool:?}");
        let allow = ChatAnswer::Choice {
            choice: ChatChoice::AllowOnce,
        };
        assert!(check_answer(&card, &allow).is_err());
        let step = drive.command(answer("g1-a", ChatChoice::AllowOnce));
        assert_eq!(step.writes.len(), 0, "{tool:?}");
    }
}

#[test]
fn a_card_hides_nothing() {
    let shown = |tool: &str, input: Value, more: Value| {
        let mut drive = working();
        card(&drive.line(&asks("a", tool, input, more)))
    };
    let run = shown("Bash", json!({"command": "echo a\r\u{1b}[2Kls"}), json!({}));
    assert_eq!(permission(&run).1, "echo a\\u{d}\\u{1b}[2Kls");

    let read = shown("Read", json!({"file_path": "/a\u{202e}b"}), json!({}));
    assert_eq!(permission(&read).1, "/a\\u{202e}b");

    let mcp = shown(
        "mcp__s__t",
        json!({"q": "\u{202e}"}),
        json!({"mcp_server": {"name": "s\u{202e}\nx"}}),
    );
    assert_eq!(
        permission(&mcp).1,
        "s\\u{202e}\\u{a}x · t\n{\n  \"q\": \"\\u{202e}\"\n}"
    );

    let write = shown(
        "Write",
        json!({"file_path": "/f\u{202e}", "content": "a\rb\u{202e}", "x\ny": "\u{200b}"}),
        json!({"decision_reason": "\u{1b}[8m"}),
    );
    let ChatAsk::Permission { files, reason, .. } = &write.ask else {
        panic!("{write:?}");
    };
    assert_eq!(files[0].path, "/f\\u{202e}");
    let lines = "@@ -0,0 +1,1 @@\n+a\\u{d}b\\u{202e}\n\\ No newline at end of text\n";
    assert_eq!(files[0].diff, lines);
    let wanted = format!("{WRITES_ALL}\nx\\u{{a}}y: \"\\u{{200b}}\"\n\\u{{1b}}[8m\n{KEEP_EDIT}");
    assert_eq!(reason.as_deref(), Some(wanted.as_str()));
}
