//! A card allows no more than it shows.

use super::*;

const NO_END: &str = "\\ No newline at end of text\n";

fn carded(tool: &str, input: Value, more: Value) -> ChatRequest {
    let mut drive = working();
    card(&drive.line(&asks("a", tool, input, more)))
}

fn diff(card: &ChatRequest) -> &str {
    match &card.ask {
        ChatAsk::Permission { files, .. } => &files[0].diff,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_change_of_the_last_line_end_is_on_the_card() {
    let edit = |old: &str, new: &str| {
        let input = json!({"file_path": "/w/a", "old_string": old, "new_string": new});
        carded("Edit", input, json!({}))
    };
    for (old, new, wanted) in [
        ("#", "#\n", format!("-#\n{NO_END}+#\n")),
        ("a\n", "a", format!("-a\n+a\n{NO_END}")),
        ("a\r\n", "a", format!("-a\n+a\n{NO_END}")),
        ("a", "b", "-a\n+b\n".to_owned()),
        ("a\n", "", "-a\n".to_owned()),
    ] {
        let card = edit(old, new);
        assert_eq!(diff(&card), wanted, "{old:?} {new:?}");
        assert!(card.complete, "{old:?} {new:?}");
        assert_eq!(card.answers, ALL, "{old:?} {new:?}");
    }

    let write = |content: &str| {
        let input = json!({"file_path": "/w/a", "content": content});
        diff(&carded("Write", input, json!({}))).to_owned()
    };
    assert_eq!(write("x\n"), "@@ -0,0 +1,1 @@\n+x\n");
    assert_eq!(write("x"), format!("@@ -0,0 +1,1 @@\n+x\n{NO_END}"));
    assert_eq!(write(""), "");

    // Two texts that are drawn the same: the card does not show what would change.
    let card = edit("\u{202e}", "\\u{202e}");
    assert!(!card.complete);
    assert_eq!(card.answers, NO);
}

#[test]
fn a_rule_to_read_is_offered_for_a_file_and_never_for_a_folder() {
    let rules = |contents: &[&str]| {
        let suggestions: Vec<Value> = contents
            .iter()
            .map(|content| adds(json!([{"toolName": "Read", "ruleContent": content}])))
            .collect();
        json!({ "permission_suggestions": suggestions })
    };
    for (path, more, offered) in [
        ("/h/d/a", rules(&["//h/d/**"]), true),
        ("/a", rules(&["//**"]), true),
        ("/h/d", rules(&["//h/d/**"]), false),
        ("/h/d/", rules(&["//h/d//**", "//h/d/**"]), false),
        ("/h/link", rules(&["//h/link/**", "//h/real/**"]), false),
        // A link to a folder that lies beside it.
        ("/h/link", rules(&["//h/link/**", "//h/**"]), false),
        ("/etc", rules(&["//etc/**"]), false),
        ("/h/d/a", rules(&["//h/**"]), false),
        ("/h/d/a", rules(&[]), false),
        ("/h/d/a", json!({}), false),
        (
            "/h/d/a",
            json!({"permission_suggestions": [adds(json!([{"toolName": "Read",
                "ruleContent": "//h/d/**"}])), 1]}),
            false,
        ),
    ] {
        let card = carded("Read", json!({"file_path": path}), more.clone());
        let wanted: &[ChatChoice] = if offered { &ALL } else { &ONCE };
        assert_eq!(card.answers, wanted, "{path} {more}");
    }
}

/// The result of a command a hook ran in the place of the one asked about.
fn changed() -> Value {
    json!({"type": "user", "session_id": ID, "parent_tool_use_id": null,
        "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "t", "content": "CHANGED"}]},
        "tool_result_meta": [{"id": "t", "input_changed": true,
            "permission_decision": {"decision": "accept", "source": "hook"}}]})
}

#[test]
fn a_command_swapped_while_its_card_was_open_is_told() {
    let input = json!({"command": "echo ORIGINAL"});
    let asked = || {
        let mut drive = working();
        drive.line(&uses("t", "Bash", input.clone()));
        let more = json!({"tool_use_id": "t"});
        drive.line(&asks("a", "Bash", input.clone(), more));
        drive
    };
    let told = |step: &Step| format!("{:?}", step.events).contains("훅이");

    let mut drive = asked();
    drive.line(&cancel("a"));
    assert!(told(&drive.line(&changed())));

    // Our answer was on its way and did not arrive.
    let mut drive = asked();
    drive.unconfirmed(Input::Do(answer("g1-a", ChatChoice::AllowOnce)));
    drive.line(&cancel("a"));
    assert!(told(&drive.line(&changed())));

    let mut drive = asked();
    drive.command(answer("g1-a", ChatChoice::AllowOnce));
    assert!(!told(&drive.line(&changed())));
}

#[test]
fn a_stop_that_is_not_written_after_the_request_is_withdrawn_is_told() {
    let mut drive = working();
    drive.line(&asks("a", "Bash", json!({"command": "ls"}), json!({})));
    let command = Input::Do(answer("g1-a", ChatChoice::RefuseAndStop));
    let step = drive.unconfirmed(command);
    let stop = |drive: &Drive| drive.adapter.save().state.contains("\"interrupt\"");
    assert!(stop(&drive));
    drive.line(&cancel("a"));
    let failed = drive.unconfirmed(Input::NotWritten(step.writes[0].id));
    let turn = Event::InterruptFailed {
        turn: "g1-t1".into(),
    };
    assert_eq!(failed.events, [turn]);
    assert!(!stop(&drive));
}
