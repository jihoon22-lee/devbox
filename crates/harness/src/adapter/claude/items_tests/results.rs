//! What the result of a call says.

use super::*;

fn command_result(more: Value, error: bool, content: &str) -> ChatItemBody {
    let mut drive = working();
    drive.line(&uses("a", "Bash", json!({"command": "ls"})));
    let step = drive.line(&came("a", content, error, more));
    body(&step.events[0]).clone()
}

#[test]
fn a_code_that_is_no_failure_is_not_guessed() {
    let more = json!({"tool_use_result":
        {"stdout": "", "returnCodeInterpretation": "No matches found"}});
    assert_eq!(
        command_result(more, false, "(Bash completed with no output)"),
        command("ls", ItemStatus::Done, None, "")
    );
    assert_eq!(
        command_result(
            json!({"tool_use_result": {"stdout": ""}}),
            false,
            "(Bash completed with no output)"
        ),
        command("ls", ItemStatus::Done, Some(0), "")
    );
    assert_eq!(
        command_result(
            json!({}),
            true,
            "<tool_use_error>no such thing</tool_use_error>"
        ),
        command("ls", ItemStatus::Failed, None, "no such thing")
    );
}

#[test]
fn a_refusal_of_the_tools_own_says_why() {
    let refused = |source: &str| {
        json!({"tool_result_meta": [{"id": "a", "non_execution_kind": "permission-rule",
            "permission_decision": {"decision": "reject", "source": source}}]})
    };
    let after = |name: &str, input: Value, source: &str| {
        let mut drive = working();
        drive.line(&uses("a", name, input));
        drive
            .line(&came("a", "not here", true, refused(source)))
            .events
    };
    let status = ItemStatus::Refused;
    let key = "g1-t1/a";
    let ls = json!({"command": "ls"});
    let file = json!({"file_path": "/f", "content": "x"});

    let said = command("ls", status, None, "not here");
    assert_eq!(
        after("Bash", ls.clone(), "config"),
        [first("a", false, said)]
    );
    assert_eq!(
        after("Read", json!({}), "config"),
        [append(key, "not here"), closed(key, status)]
    );
    assert_eq!(
        after("Write", file.clone(), "config"),
        [closed(key, status)]
    );
    for (name, input) in [("Bash", ls), ("Read", json!({})), ("Write", file)] {
        assert_eq!(
            after(name, input, "user_reject"),
            [closed(key, status)],
            "{name}"
        );
    }
}

#[test]
fn a_file_written_over_shows_what_changed() {
    let changed = |patch: Value| {
        let mut drive = working();
        drive.line(&uses(
            "a",
            "Write",
            json!({"file_path": "/f", "content": "x"}),
        ));
        let result = json!({"tool_use_result":
            {"type": "update", "filePath": "/g", "structuredPatch": patch}});
        let step = drive.line(&came("a", "done", false, result));
        body(&step.events[0]).clone()
    };
    let hunk = json!({"oldStart": 1, "oldLines": 5, "newStart": 1, "newLines": 5,
        "lines": [" a", "-b", "+X", " c", " d", " b"]});
    let diff = "@@ -1,5 +1,5 @@\n a\n-b\n+X\n c\n d\n b\n";
    let (edit, done) = (ChatFileChange::Edit, ItemStatus::Done);
    assert_eq!(
        changed(json!([hunk])),
        files("/g", edit.clone(), diff, done)
    );
    assert_eq!(changed(json!([])), files("/g", edit, "", done));
}

#[test]
fn every_character_written_into_a_file_is_shown() {
    let odd = "rm x\rsafe\n\u{1b}]0;\nx\u{202e}y";
    let written = "rm x\\u{d}safe\n\\u{1b}]0;\nx\\u{202e}y";
    let closed = |name: &str, input: Value, result: Value| {
        let mut drive = working();
        drive.line(&uses("a", name, input));
        let step = drive.line(&came(
            "a",
            "done",
            false,
            json!({"tool_use_result": result}),
        ));
        body(&step.events[0]).clone()
    };

    let wrote = closed(
        "Write",
        json!({"file_path": "/f", "content": odd}),
        json!({"type": "create", "filePath": "/f", "content": odd}),
    );
    let lines: String = written.lines().map(|line| format!("+{line}\n")).collect();
    let diff = format!("@@ -0,0 +1,3 @@\n{lines}\\ No newline at end of text\n");
    assert_eq!(
        wrote,
        files("/f", ChatFileChange::Add, &diff, ItemStatus::Done)
    );

    let hunk = json!({"oldStart": 1, "oldLines": 0, "newStart": 1, "newLines": 3,
        "lines": ["+rm x\rsafe", "+\u{1b}]0;", "+x\u{202e}y"]});
    let edited = closed(
        "Edit",
        json!({"file_path": "/f", "old_string": "", "new_string": odd}),
        json!({"filePath": "/f", "structuredPatch": [hunk]}),
    );
    let diff = format!("@@ -1,0 +1,3 @@\n{lines}");
    assert_eq!(
        edited,
        files("/f", ChatFileChange::Edit, &diff, ItemStatus::Done)
    );
}

#[test]
fn output_the_tool_cut_is_not_told_as_whole() {
    let more = json!({"tool_use_result": {"stdout": "start", "persistedOutputSize": 105}});
    let ChatItemBody::Command { output, .. } = command_result(more, false, "x") else {
        panic!("not a command");
    };
    // The mark says where something is missing.
    assert_eq!((output.text.as_str(), output.left_out), ("start\n…\n", 100));
}

#[test]
fn two_subagents_with_one_id_keep_their_own_output() {
    let mut drive = working();
    let inside = |parent: &str, mut line: Value| {
        line["parent_tool_use_id"] = json!(parent);
        line
    };
    for parent in ["a", "b"] {
        drive.line(&uses(parent, "Agent", json!({})));
        let line = uses("call_0", "Bash", json!({"command": format!("in {parent}")}));
        drive.line(&inside(parent, line));
    }
    for (parent, key) in [("a", "call_0"), ("b", "call_0~2")] {
        let text = format!("output of {parent}");
        let step = drive.line(&inside(parent, came("call_0", &text, false, json!({}))));
        let done = command(&format!("in {parent}"), ItemStatus::Done, None, &text);
        assert_eq!(step.events, [first(key, false, done)]);
    }

    // The line of the call in `a` was lost: its result says nothing of the one in `b`.
    let line = uses("call_1", "Bash", json!({"command": "in b"}));
    drive.line(&inside("b", line));
    for line in [
        inside("a", came("call_1", "output of a", false, json!({}))),
        came("call_1", "output of a", false, json!({})),
    ] {
        assert_eq!(drive.line(&line).events, []);
    }
    let step = drive.line(&inside(
        "b",
        came("call_1", "output of b", false, json!({})),
    ));
    let done = command("in b", ItemStatus::Done, None, "output of b");
    assert_eq!(step.events, [first("call_1", false, done)]);
}

#[test]
fn a_subagents_success_does_not_say_its_code() {
    assert_eq!(
        command_result(json!({}), false, "two lines"),
        command("ls", ItemStatus::Done, None, "two lines")
    );
}

#[test]
fn a_deleted_cell_shows_only_what_was_there() {
    let mut drive = working();
    let input = json!({"notebook_path": "/n", "edit_mode": "delete", "new_source": "x"});
    drive.line(&uses("a", "NotebookEdit", input));
    let more = json!({"tool_use_result": {"notebook_path": "/n", "edit_mode": "delete",
        "old_source": "gone", "new_source": "x"}});
    let step = drive.line(&came("a", "done", false, more));
    let diff = "-gone\n\\ No newline at end of text\n";
    let wanted = files("/n", ChatFileChange::Edit, diff, ItemStatus::Done);
    assert_eq!(body(&step.events[0]), &wanted);
}

#[test]
fn an_id_used_again_is_another_item() {
    let mut drive = working();
    let remove = uses("call_0", "Bash", json!({"command": "rm -rf build"}));
    drive.line(&remove);
    drive.line(&came("call_0", "", false, json!({})));
    let step = drive.line(&uses("call_0", "Bash", json!({"command": "ls"})));
    let ls = first("call_0~2", true, running("ls"));
    assert_eq!(step.events, [ls]);
    let step = drive.line(&came("call_0", "here", false, json!({})));
    let done = command("ls", ItemStatus::Done, None, "here");
    assert_eq!(step.events, [first("call_0~2", false, done)]);
    // Neither is open any more.
    assert_eq!(
        drive.line(&came("call_0", "late", false, json!({}))).events,
        []
    );

    // A subagent's call with the id of the call that started it.
    let step = drive.line(&uses("call_1", "Agent", json!({})));
    assert_eq!(step.events.len(), 1);
    let mut inside = uses("call_1", "Bash", json!({"command": "pwd"}));
    inside["parent_tool_use_id"] = json!("call_1");
    let step = drive.line(&inside);
    assert_eq!(step.events, [first("call_1~2", true, running("pwd"))]);
    let inner = json!({"parent_tool_use_id": "call_1"});
    let step = drive.line(&came("call_1", "/w", false, inner));
    assert!(matches!(&step.events[..], [Event::Item(u)] if u.key == "g1-t1/call_1~2"));
    let step = drive.line(&came("call_1", "report", false, json!({})));
    assert_eq!(
        step.events,
        [
            append("g1-t1/call_1", "report"),
            closed("g1-t1/call_1", ItemStatus::Done)
        ]
    );

    // The count starts over with the turn, and work without a turn keeps its own.
    drive.line(&json!({"type": "result", "session_id": ID}));
    let mut alone = uses("call_0", "Bash", json!({"command": "a"}));
    alone["parent_tool_use_id"] = json!("gone");
    let keys = |step: Step| match &step.events[..] {
        [Event::Item(update)] => update.key.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(keys(drive.line(&alone)), "g1/call_0");
    assert_eq!(keys(drive.line(&alone)), "g1/call_0~2");
    drive.line(
        &json!({"type": "system", "subtype": "status", "status": "requesting",
        "session_id": ID}),
    );
    let again = uses("call_0", "Bash", json!({"command": "b"}));
    assert_eq!(keys(drive.line(&again)), "g1-t2/call_0");
    assert_eq!(keys(drive.line(&alone)), "g1/call_0~3");
}
