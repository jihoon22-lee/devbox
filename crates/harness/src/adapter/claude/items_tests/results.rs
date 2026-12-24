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
        command_result(json!({}), false, "(Bash completed with no output)"),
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
    let diff = format!("@@ -0,0 +1,3 @@\n{lines}");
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
