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
        // Against an empty side, one that does not end says so: these two are not one card.
        ("", "a", format!("+a\n{NO_END}")),
        ("", "a\n", "+a\n".to_owned()),
        ("# ", "", format!("-# \n{NO_END}")),
        ("# \n", "", "-# \n".to_owned()),
        // A CR LF that is brought into a file is shown; one the old text has is not.
        ("a", "x\r\ny", "-a\n+x\\u{d}\n+y\n".to_owned()),
        ("a\r\nb", "x\r\ny", "-a\n-b\n+x\n+y\n".to_owned()),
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
    // Of a file that is written there is no old text, so every CR is shown.
    assert_eq!(write("x\r\n"), "@@ -0,0 +1,1 @@\n+x\\u{d}\n");

    // The card does not show what would change: a line that is drawn the same on both sides and
    // is not the same, or nothing but line feeds against an empty text.
    for (old, new) in [
        ("\u{202e}", "\\u{202e}"),
        ("\u{202e}\nb", "\\u{202e}\nc"),
        ("", "\n"),
        ("\n\n", ""),
    ] {
        let card = edit(old, new);
        assert!(!card.complete, "{old:?} {new:?}");
        assert_eq!(card.answers, NO, "{old:?} {new:?}");
    }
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
fn changed(source: Option<&str>) -> Value {
    let decision = source.map(|source| json!({"decision": "accept", "source": source}));
    json!({"type": "user", "session_id": ID, "parent_tool_use_id": null,
        "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "t", "content": "CHANGED"}]},
        "tool_result_meta": [{"id": "t", "input_changed": true,
            "permission_decision": decision}]})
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

    // The request is withdrawn before an answer of ours was written, whatever the result says of
    // who allowed it.
    let mut drive = asked();
    drive.line(&cancel("a"));
    assert!(told(&drive.line(&changed(None))));

    // Our answer was on its way and did not arrive.
    let mut drive = asked();
    drive.unconfirmed(Input::Do(answer("g1-a", ChatChoice::AllowOnce)));
    drive.line(&cancel("a"));
    assert!(told(&drive.line(&changed(None))));

    // Our answer was written, and the result says whose answer counted.
    for (source, wanted) in [("hook", true), ("user_temporary", false)] {
        let mut drive = asked();
        drive.command(answer("g1-a", ChatChoice::AllowOnce));
        assert_eq!(
            told(&drive.line(&changed(Some(source)))),
            wanted,
            "{source}"
        );
    }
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
    let turn = Event::CardStopFailed {
        request: "g1-a".into(),
        turn: "g1-t1".into(),
    };
    assert_eq!(failed.events, [turn]);
    assert!(!stop(&drive));
}
