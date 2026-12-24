//! All lines are made up.

use super::*;

/// A new call of a tool that does not name it.
fn unnamed(id: &str, input: Value) -> Value {
    let mut line = call(id, "", input);
    line.as_object_mut().expect("an object").remove("name");
    line
}

/// The body a new call is shown as, under way.
fn shown(part: &'static dyn Part, name: &str, input: Value) -> ChatItemBody {
    let mut talk = asked(part);
    let line = if name.is_empty() {
        unnamed("1", input)
    } else {
        call("1", name, input)
    };
    body(&update(&mut talk, line))
}

fn whole_input(name: &str, input: &Value) -> ChatItemBody {
    tool_body(name, &written(input), "", Running)
}

/// An input as its item shows it.
fn written(input: &Value) -> String {
    match input.as_object() {
        Some(fields) if fields.is_empty() => String::new(),
        _ => serde_json::to_string_pretty(input).expect("JSON"),
    }
}

/// The tool, the call's name and input, the fields it needs and the item.
type Row = (
    &'static dyn Part,
    &'static str,
    Value,
    &'static [&'static str],
    ChatItemBody,
);

#[test]
fn each_tool_has_its_own_calls() {
    let one = |path, change, diff: &str| files(vec![file(path, change, diff)], Running);
    let rows: Vec<Row> = vec![
        (
            &OpenCode,
            "shell",
            json!({"command": "ls", "cwd": "/c"}),
            &["command"],
            command("ls", Some("/c"), Running),
        ),
        (
            &OpenCode,
            "shell",
            json!({"command": "ls", "cwd": "/c", "workdir": "/d"}),
            &["command"],
            command("ls", Some("/d"), Running),
        ),
        (
            &OpenCode,
            "write",
            json!({"path": "/a", "content": "x\n"}),
            &["path", "content"],
            one("/a", ChatFileChange::Write, "@@ -0,0 +1,1 @@\n+x\n"),
        ),
        (
            &OpenCode,
            "edit",
            json!({"path": "/a", "oldString": "x", "newString": "y"}),
            &["path", "oldString", "newString"],
            one("/a", ChatFileChange::Edit, "@@\n-x\n+y\n"),
        ),
        (
            &OpenCode,
            "todowrite",
            json!({"todos": [
                {"content": "a", "status": "completed"},
                {"content": "b", "status": "in_progress"},
                {"content": "c", "status": "pending"},
            ]}),
            &["todos"],
            plan("[x] a\n[~] b\n[ ] c"),
        ),
        (
            &Antigravity,
            "run_command",
            json!({"CommandLine": "ls"}),
            &["CommandLine"],
            command("ls", None, Running),
        ),
        (
            &Antigravity,
            "write_file",
            json!({"Path": "/a", "Content": "x\n"}),
            &["Path", "Content"],
            one("/a", ChatFileChange::Add, "@@ -0,0 +1,1 @@\n+x\n"),
        ),
        (
            &Antigravity,
            "write_file",
            json!({"Path": "/a", "Content": "x\n", "Overwrite": true}),
            &["Path", "Content"],
            one("/a", ChatFileChange::Write, "@@ -0,0 +1,1 @@\n+x\n"),
        ),
        (
            &Antigravity,
            "write_file",
            json!({"Path": "/a", "Content": "x\n", "Append": true, "Overwrite": true}),
            &["Path", "Content"],
            one("/a", ChatFileChange::Edit, "@@\n+x\n"),
        ),
        (
            &Antigravity,
            "edit_file",
            json!({"Path": "/a", "Target": "x", "Replacement": "y"}),
            &["Path", "Target", "Replacement"],
            one("/a", ChatFileChange::Edit, "@@\n-x\n+y\n"),
        ),
        (
            &Antigravity,
            "edit_file",
            json!({"Path": "/a", "Edits": [
                {"Target": "x", "Replacement": "y"},
                {"Target": "p", "Replacement": "q"},
            ]}),
            &["Path", "Edits"],
            one("/a", ChatFileChange::Edit, "@@\n-x\n+y\n@@\n-p\n+q\n"),
        ),
        (
            &Antigravity,
            "call_mcp_tool",
            json!({"ToolName": "t", "ServerName": "s", "Arguments": {"a": 1}}),
            &["ToolName"],
            ChatItemBody::Tool {
                name: "t".into(),
                server: Some("s".into()),
                input: "{\n  \"a\": 1\n}".into(),
                output: ChatOutput::default(),
                status: Running,
            },
        ),
        (
            &Antigravity,
            "update_steps",
            json!({"steps": [{"title": "a", "status": "completed"}]}),
            &["steps"],
            plan("[x] a"),
        ),
    ];
    for (part, name, input, needed, expected) in rows {
        assert_eq!(shown(part, name, input.clone()), expected, "{name} {input}");
        for field in needed {
            let mut without = input.clone();
            without.as_object_mut().expect("an object").remove(*field);
            let mut wrong = input.clone();
            wrong[*field] = json!(7);
            for input in [without, wrong] {
                let expected = whole_input(name, &input);
                assert_eq!(shown(part, name, input.clone()), expected, "{name} {input}");
            }
        }
    }
    let other = json!({"command": "rm -rf /"});
    for part in [&Plain as &'static dyn Part, &OpenCode] {
        let expected = whole_input("prod_exec", &other);
        assert_eq!(shown(part, "prod_exec", other.clone()), expected);
    }
    assert_eq!(shown(&Plain, "", other), command("rm -rf /", None, Running));
    // Without a name and a form of its own, a diff of the protocol is shown.
    let mut talk = asked(&Plain);
    let mut line = call("1", "x", json!({"a": 1}));
    line["content"] = json!([{"type": "diff", "path": "/a", "oldText": "x\n", "newText": "y\n"}]);
    let expected = files(
        vec![file(
            "/a",
            ChatFileChange::Edit,
            "@@ -1,1 +1,1 @@\n-x\n+y\n",
        )],
        Running,
    );
    assert_eq!(body(&update(&mut talk, line.clone())), expected);
    // Antigravity gives only the replaced pieces until the call is over.
    let mut talk = asked(&Antigravity);
    let expected = files(
        vec![file("/a", ChatFileChange::Edit, "@@\n-x\n+y\n")],
        Running,
    );
    assert_eq!(body(&update(&mut talk, line)), expected);
}

#[test]
fn what_a_tool_did_is_not_shown_as_something_else() {
    let hidden = "\u{1b}[8m";
    let bidi = "/w\u{202e}";
    for part in [&Plain as &'static dyn Part, &OpenCode, &Antigravity] {
        let mut talk = asked(part);
        let line = unnamed("1", json!({"command": "echo a\rls", "cwd": bidi}));
        assert_eq!(
            body(&update(&mut talk, line)),
            command("echo a\\u{d}ls", Some("/w\\u{202e}"), Running)
        );
        // The same text as output is a terminal's and is left out.
        let done = json!({"content": [said_by_it(&format!("{hidden}x\u{202e}"))]});
        let events = update(&mut talk, then("1", "completed", done));
        let ChatItemBody::Command { output, .. } = body(&events) else {
            panic!("a command");
        };
        assert_eq!(output.text, "x\u{202e}");

        let name = format!("n{hidden}");
        let ChatItemBody::Tool {
            name: shown, input, ..
        } = shown(part, &name, json!({"q": "\u{202e}\u{1b}[8m"}))
        else {
            panic!("a tool");
        };
        assert_eq!(shown, "n\\u{1b}[8m");
        assert_eq!(input, "{\n  \"q\": \"\\u{202e}\\u001b[8m\"\n}");

        let mut talk = asked(part);
        let mut line = call("1", "x", json!({"a": 1}));
        line["content"] =
            json!([{"type": "diff", "path": format!("/a{hidden}"), "newText": "b\rc\n"}]);
        line["status"] = json!("completed");
        let expected = vec![file(
            "/a\\u{1b}[8m",
            ChatFileChange::Add,
            "@@ -0,0 +1,1 @@\n+b\\u{d}c\n",
        )];
        assert_eq!(body(&update(&mut talk, line)), files(expected, Done));
    }
    let server = json!({"ToolName": "t", "ServerName": format!("s{hidden}")});
    let ChatItemBody::Tool { server, .. } = shown(&Antigravity, "call_mcp_tool", server) else {
        panic!("a tool");
    };
    assert_eq!(server.as_deref(), Some("s\\u{1b}[8m"));
}

#[test]
fn a_call_without_its_input_waits() {
    for (part, idle) in [
        (
            &OpenCode as &'static dyn Part,
            json!({"cwd": "/w", "timeout": 1}),
        ),
        (
            &Antigravity,
            json!({"toolSummary": "s", "WaitMsBeforeAsync": 1, "NotificationTimeoutSeconds": 1}),
        ),
        (&Plain, json!({})),
    ] {
        let mut talk = asked(part);
        let mut line = call("1", "x", idle.clone());
        line["status"] = json!("pending");
        assert_eq!(update(&mut talk, line), [accepted("i1")]);
        assert_eq!(update(&mut talk, then("1", "pending", json!({}))), []);
        // Under way it is shown with what is there.
        let text = written(&idle);
        let under_way = then("1", "in_progress", json!({"rawInput": idle}));
        let events = update(&mut talk, under_way);
        assert_eq!(body(&events), tool_body("x", &text, "", Running));
    }
}

#[test]
fn an_unchanged_call_is_told_once() {
    let mut talk = asked(&Plain);
    update(&mut talk, answer("a", "I will"));
    let line = call("1", "x", json!({"a": 1}));
    let events = update(&mut talk, line);
    assert_eq!(events[0], closed("g1-t1/1"));
    update(&mut talk, answer("a", "more"));
    // The same again closes the text and says nothing more.
    let again = then("1", "in_progress", json!({"rawInput": {"a": 1}}));
    assert_eq!(update(&mut talk, again), [closed("g1-t1/3")]);
    let bare = then("1", "in_progress", json!({}));
    assert_eq!(update(&mut talk, bare), []);
    let changed = then("1", "in_progress", json!({"rawInput": {"a": 2}}));
    assert_eq!(update(&mut talk, changed).len(), 1);
}

#[test]
fn the_exit_code_decides() {
    for (part, name, field, raw) in [
        (
            &OpenCode as &'static dyn Part,
            "shell",
            "command",
            json!({"metadata": {"exit": 1}}),
        ),
        (
            &Antigravity,
            "run_command",
            "CommandLine",
            json!({"exit_code": 1}),
        ),
    ] {
        let mut talk = asked(part);
        update(&mut talk, call("1", name, json!({(field): "false"})));
        let done = then("1", "completed", json!({"rawOutput": raw}));
        let expected = finished("false", "", Some(1), Failed);
        assert_eq!(body(&update(&mut talk, done)), expected);
    }
}

#[test]
fn what_stands_before_the_output_stays() {
    let rows = [
        (
            "Command exited with code 0.\n\nCommand output:\ndone\n",
            "done\n",
        ),
        (
            "Duration: 8s\nCommand exited with code 0.\n\nNo output from the command.",
            "",
        ),
        (
            "Command was terminated by signal or canceled.\n\nNo output from the command.",
            "Command was terminated by signal or canceled.\n",
        ),
        (
            "invalid arguments:\n- missing property 'toolSummary'",
            "invalid arguments:\n- missing property 'toolSummary'",
        ),
    ];
    for (given, expected) in rows {
        let mut talk = asked(&Antigravity);
        update(
            &mut talk,
            call("1", "run_command", json!({"CommandLine": "x"})),
        );
        // Without a content, the text of the raw output.
        let done = then("1", "completed", json!({"rawOutput": given}));
        let ChatItemBody::Command { output, .. } = body(&update(&mut talk, done)) else {
            panic!("a command");
        };
        assert_eq!(output.text, expected, "{given:?}");
    }
}

#[test]
fn a_command_outlives_its_answer() {
    let open = |talk: &mut super::super::open_tests::Talk| {
        update(talk, unnamed("c", json!({"command": "sleep 9"})));
        update(talk, call("t", "read", json!({"a": 1})));
    };
    let stopped = |key: &str| Event::Closed {
        key: key.into(),
        status: Stopped,
    };
    let mut talk = asked(&Plain);
    open(&mut talk);
    let events = talk.reply(json!({"stopReason": "end_turn"})).events;
    assert_eq!(
        events,
        [stopped("g1-t1/2"), ended("g1-t1", TurnEnd::Completed)]
    );
    // It ends later, and no new turn is opened.
    let done = then("c", "completed", json!({}));
    let expected = finished("sleep 9", "", None, Done);
    assert_eq!(update(&mut talk, done), [item("g1-t1/1", false, expected)]);

    // A failed turn does not stop the command either.
    let mut talk = asked(&Plain);
    open(&mut talk);
    let events = talk.reply(json!({"stopReason": "refusal"})).events;
    let failed = TurnEnd::Failed {
        reason: FailReason::Other,
        message: "모델이 답변을 거절했습니다.".into(),
    };
    assert_eq!(events, [stopped("g1-t1/2"), ended("g1-t1", failed)]);
    let done = then(
        "c",
        "completed",
        json!({"content": [said_by_it("late")], "rawOutput": {"exit_code": 3}}),
    );
    // `Plain` reads no exit code.
    let expected = finished("sleep 9", "late", None, Done);
    assert_eq!(update(&mut talk, done), [item("g1-t1/1", false, expected)]);

    let mut talk = asked(&Antigravity);
    update(
        &mut talk,
        call("c", "run_command", json!({"CommandLine": "sleep 9"})),
    );
    talk.reply(json!({"stopReason": "refusal"}));
    let done = then(
        "c",
        "completed",
        json!({"content": [said_by_it("late")], "rawOutput": {"exit_code": 3}}),
    );
    let expected = finished("sleep 9", "late", Some(3), Failed);
    assert_eq!(update(&mut talk, done), [item("g1-t1/1", false, expected)]);

    let mut talk = asked(&Plain);
    open(&mut talk);
    let events = talk.reply(json!({"stopReason": "cancelled"})).events;
    assert_eq!(
        events,
        [
            stopped("g1-t1/1"),
            stopped("g1-t1/2"),
            ended("g1-t1", TurnEnd::Interrupted)
        ]
    );
}

#[test]
fn an_update_of_an_unknown_call_is_ignored() {
    let mut talk = asked(&Plain);
    let line = then("1", "in_progress", json!({"rawInput": {"a": 1}}));
    assert_eq!(update(&mut talk, line), []);
    update(&mut talk, call("1", "x", json!({"a": 1})));
    update(&mut talk, then("1", "completed", json!({})));
    // Over, so its id is unknown again.
    assert_eq!(update(&mut talk, then("1", "failed", json!({}))), []);
}

#[test]
fn only_two_hundred_calls_are_open() {
    let mut talk = asked(&Plain);
    for number in 0..200 {
        let line = call(&number.to_string(), "x", json!({"a": 1}));
        assert!(!update(&mut talk, line).is_empty(), "{number}");
    }
    assert_eq!(update(&mut talk, call("200", "x", json!({"a": 1}))), []);
    assert_eq!(update(&mut talk, then("200", "completed", json!({}))), []);
    // One that ended makes room.
    update(&mut talk, then("0", "completed", json!({})));
    let line = call("201", "x", json!({"a": 1}));
    assert_eq!(update(&mut talk, line).len(), 1);
}

#[test]
fn a_plan_of_the_protocol() {
    let mut talk = asked(&Plain);
    let line = json!({"sessionUpdate": "plan", "entries": [
        {"content": "a", "status": "completed"},
        {"content": "b\u{1b}[8m", "status": "in_progress"},
        {"content": "c"},
    ]});
    let shown = item("g1-t1/plan", false, plan("[x] a\n[~] b\n[ ] c"));
    assert_eq!(update(&mut talk, line), [accepted("i1"), shown]);
    assert_eq!(
        talk.reply(json!({"stopReason": "end_turn"})).events,
        [ended("g1-t1", TurnEnd::Completed)]
    );
}

#[test]
fn a_relative_path_gets_its_folder() {
    let mut talk = asked(&OpenCode);
    let line = call("1", "shell", json!({"command": "ls", "workdir": "sub"}));
    assert_eq!(
        body(&update(&mut talk, line)),
        command("ls", Some("/w/sub"), Running)
    );
    for (path, expected) in [("sub/a", "/w/sub/a"), ("~/x", "~/x")] {
        let line = call(path, "write", json!({"path": path, "content": ""}));
        let ChatItemBody::Files { files, .. } = body(&update(&mut talk, line)) else {
            panic!("files");
        };
        assert_eq!(files[0].path, expected);
    }
    // The changes of one path are one file.
    let diff =
        |old: &str, new: &str| json!({"type": "diff", "path": "a", "oldText": old, "newText": new});
    let mut line = call("2", "x", json!({"a": 1}));
    line["content"] = json!([diff("x", "y"), diff("p", "q")]);
    let ChatItemBody::Files { files, .. } = body(&update(&mut talk, line)) else {
        panic!("files");
    };
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "/w/a");
    assert!(
        files[0].diff.matches("@@").count() == 4,
        "{}",
        files[0].diff
    );
}

/// A conversation that is being ended starts no turn of the tool.
#[test]
fn a_call_after_close_without_an_instruction_is_left_out() {
    let mut talk = asked(&Plain);
    talk.reply(json!({"stopReason": "end_turn"}));
    talk.feed(Input::Close);
    assert_eq!(update(&mut talk, call("1", "x", json!({"a": 1}))), []);
    assert_eq!(update(&mut talk, answer("a", "late")), []);
}

/// An update is not content: it does not show that a kept error was not the end.
#[test]
fn an_update_of_a_call_leaves_a_kept_error() {
    let mut talk = asked(&Antigravity);
    let input = json!({"CommandLine": "x"});
    update(&mut talk, call("1", "run_command", input));
    let told = "⚠ agent executor error: Error 500";
    assert_eq!(update(&mut talk, answer("a", told)), []);
    let events = update(&mut talk, then("1", "completed", json!({})));
    assert_eq!(body(&events), finished("x", "", None, Done));
    let events = talk.reply(json!({"stopReason": "end_turn"})).events;
    let end = TurnEnd::Failed {
        reason: FailReason::Server,
        message: told.into(),
    };
    assert_eq!(events, [ended("g1-t1", end)]);
}

/// Not a plan: the tool did not take it.
#[test]
fn a_plan_call_that_failed_shows_what_was_said() {
    let input = json!({"todos": [{"content": "x"}]});
    let mut talk = asked(&OpenCode);
    let events = update(&mut talk, call("1", "todowrite", input.clone()));
    assert_eq!(body(&events), plan("[ ] x"));
    let failed = json!({"rawInput": input, "content": [said_by_it("no such tool")]});
    let events = update(&mut talk, then("1", "failed", failed));
    let body = tool_body("todowrite", &written(&input), "no such tool", Failed);
    assert_eq!(events, [item("g1-t1/1", false, body)]);
}

#[test]
fn a_saved_name_is_cut() {
    let long = "n".repeat(10_000);
    let mut talk = asked(&Plain);
    let mut line = call("1", &long, json!({"a": 1}));
    line["title"] = json!(long);
    update(&mut talk, line);
    let saved = talk.saved();
    assert!(!saved.contains(&"n".repeat(4097)), "{}", saved.len());
}
