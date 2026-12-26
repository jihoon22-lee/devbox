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
    // An id with half a character is not sent back as another one.
    let mut talk = asked(&Plain);
    let line = br#"{"id":0,"method":"session/request_permission","params":{"sessionId":"n1","toolCall":{"rawInput":{"command":"ls"}},"options":[{"optionId":"once","kind":"allow_once"},{"optionId":"no\ud83d","kind":"reject_once"}]}}"#;
    assert!(!card(&talk.raw(line).events).complete);
    let step = talk.feed(answer("g1-r1", Refuse));
    assert_eq!(sent(&step), [cancelled(0)]);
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
            words("도구: shell\ncommand: ls"),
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
        let words = (name == "edit_file").then_some(all);
        assert_eq!(
            parts(&card),
            (PermissionAction::Tool, subject.as_str(), None, words)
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
    // What such a tool runs its commands in is not known.
    let expected = (PermissionAction::Tool, "rm -rf /", None, None);
    assert_eq!(parts(&unnamed), expected);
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

/// The card of a named call with this input and these diffs, as path and new text.
fn with_diffs(
    part: &'static dyn Part,
    name: &str,
    input: Value,
    diffs: &[(&str, &str)],
) -> ChatRequest {
    let content: Vec<Value> = diffs
        .iter()
        .map(|(path, new)| json!({"type": "diff", "path": path, "newText": new}))
        .collect();
    let mut call = json!({"toolCallId": "c", "name": name, "content": content});
    call["rawInput"] = input;
    card(&ask(&mut asked(part), 0, call).events)
}

#[test]
fn a_diff_does_not_stand_in_for_the_rest_of_the_request() {
    let none = Value::Null;
    let diff: &[(&str, &str)] = &[("/a", "x")];
    for name in ["shell", "write"] {
        assert!(!with_diffs(&OpenCode, name, none.clone(), diff).complete);
    }
    let input = json!({"path": "/a", "content": "zzz"});
    let other = with_diffs(&OpenCode, "write", input, &[("/etc/hosts", "x")]);
    assert_eq!(parts(&other).3, Some("content: zzz\npath: /a"));
    // A relative path is the one in the folder.
    let input = json!({"path": "a", "content": "x"});
    let same = with_diffs(&OpenCode, "write", input, &[("/w/a", "x")]);
    assert_eq!((same.complete, parts(&same).3), (true, None));
    let input = json!({"path": "/a", "content": "zzz"});
    let changed = with_diffs(&OpenCode, "write", input, diff);
    assert_eq!(parts(&changed).3, Some("content: zzz"));

    // Antigravity shows its input, so a diff it drops must be of the same files.
    let command = json!({"CommandLine": "ls"});
    assert!(!with_diffs(&Antigravity, "run_command", command, diff).complete);
    let edit = json!({"Path": "/a", "Target": "a", "Replacement": "b"});
    assert!(with_diffs(&Antigravity, "edit_file", edit.clone(), diff).complete);
    for diffs in [&[("/b", "x")][..], &[("/a", "x"), ("/b", "x")]] {
        assert!(!with_diffs(&Antigravity, "edit_file", edit.clone(), diffs).complete);
    }
}

#[test]
fn complete_follows_from_what_the_card_shows() {
    // Antigravity drops the diff of an unnamed command, so nothing shows it.
    let diff = json!({"type": "diff", "path": "/a", "newText": "x"});
    let input = json!({"command": "ls"});
    let call = json!({"toolCallId": "c", "rawInput": input, "content": [diff]});
    assert!(!card(&ask(&mut asked(&Antigravity), 0, call).events).complete);

    // The words for a path do not hide that the diff is of another file.
    let edits = json!([{"Target": "a", "Replacement": "b"}]);
    let input = json!({"Path": "/a", "Edits": edits, "Target": "a"});
    let other = with_diffs(&Antigravity, "edit_file", input, &[("/b", "x")]);
    assert!(!other.complete);
    let reason = parts(&other).3.expect("a reason");
    assert!(reason.contains("\nPath: /a"), "{reason}");
}

/// An OpenCode `edit` of `/a` with the diff of the whole file.
fn whole_edit(input: Value, old: &str, new: &str) -> ChatRequest {
    let diff = json!({"type": "diff", "path": "/a", "oldText": old, "newText": new});
    let call = json!({"toolCallId": "c", "name": "edit", "rawInput": input, "content": [diff]});
    card(&ask(&mut asked(&OpenCode), 0, call).events)
}

#[test]
fn a_field_is_shown_only_when_the_diff_holds_it() {
    let input = json!({"path": "/a", "oldString": "two", "newString": "TWO"});
    let held = whole_edit(input.clone(), "one\ntwo\n", "one\nTWO\n");
    assert_eq!((held.complete, parts(&held).3), (true, None));
    let not = whole_edit(input.clone(), "one\ntwo\n", "one\n2\n");
    assert_eq!(parts(&not).3, Some("newString: TWO\noldString: two"));
    // Nothing changes by the diff, and the input says something does.
    assert!(!whole_edit(input, "one\ntwo\n", "one\ntwo\n").complete);
    let input = json!({"path": "/a", "mode": "x"});
    let unknown = whole_edit(input, "one\n", "two\n");
    assert_eq!(parts(&unknown).3, Some("mode: x\npath: /a"));
}

#[test]
fn a_path_is_compared_as_it_resolves() {
    for (named, diffed) in [
        ("./a.txt", "/w/a.txt"),
        ("../sib/b.txt", "/sib/b.txt"),
        ("sub/../c.txt", "/w/c.txt"),
        ("/w/./f.txt", "/w/f.txt"),
        ("/w//f.txt", "/w/f.txt"),
    ] {
        let input = json!({"path": named, "content": "x"});
        let card = with_diffs(&OpenCode, "write", input, &[(diffed, "x")]);
        assert_eq!((card.complete, parts(&card).3), (true, None), "{named}");
    }
    // The home folder is not known: both paths are shown.
    let input = json!({"path": "~/d.txt", "content": "x"});
    let home = with_diffs(&OpenCode, "write", input, &[("/home/u/d.txt", "x")]);
    assert_eq!(
        (home.complete, parts(&home).3),
        (true, Some("path: ~/d.txt"))
    );
    for (named, diffed) in [
        ("~/d.txt", "/home/u/xd.txt"),
        ("~/../d.txt", "/home/u/d.txt"),
        ("~", "/home/u"),
        ("../a", "/w/a"),
    ] {
        let input = json!({"path": named, "content": "x"});
        let card = with_diffs(&OpenCode, "write", input, &[(diffed, "x")]);
        assert!(!card.complete, "{named}");
    }
}

#[test]
fn an_edit_is_shown_only_when_it_gives_the_diff() {
    let edit = |old: &str, new: &str, every: bool| json!({"path": "/a", "oldString": old, "newString": new, "replaceAll": every});
    let other = whole_edit(edit("one", "three", false), "one\ntwo\n", "one\nTWO\n");
    let listed = "newString: three\noldString: one";
    assert_eq!((other.complete, parts(&other).3), (true, Some(listed)));
    let emptied = whole_edit(edit("one", "", false), "one\ntwo\n", "one\nTWO\n");
    assert_eq!(parts(&emptied).3, Some("newString: \noldString: one"));
    let every = whole_edit(edit("a", "b", true), "a a\n", "b b\n");
    let said = "같은 글이 여러 곳에 있으면 모두 바꿉니다.";
    assert_eq!(parts(&every).3, Some(said));
    let once = whole_edit(edit("a", "b", false), "a a\n", "b b\n");
    assert_eq!(parts(&once).3, Some("newString: b\noldString: a"));
}

#[test]
fn a_files_card_names_another_tool_and_its_folder() {
    let diff = json!({"type": "diff", "path": "/a", "newText": "x"});
    let input = json!({"command": "rm -rf /", "cwd": "/etc"});
    for name in ["prod_exec", "shell"] {
        let call = json!({"toolCallId": "c", "name": name, "rawInput": input, "content": [diff]});
        let card = card(&ask(&mut asked(&OpenCode), 0, call).events);
        let expected = match name {
            "shell" => "도구: shell\ncommand: rm -rf /\ncwd: /etc",
            _ => "도구: prod_exec\ncommand: rm -rf /",
        };
        assert_eq!(parts(&card).3, Some(expected));
    }
}

#[test]
fn an_empty_write_says_that_nothing_stays() {
    let input = json!({"path": "/a", "content": ""});
    let call = json!({"toolCallId": "c", "name": "write", "rawInput": input});
    let card = card(&ask(&mut asked(&OpenCode), 0, call).events);
    let said = "이 파일을 빈 파일로 만듭니다. 이미 있던 내용은 남지 않습니다.";
    assert_eq!((card.complete, parts(&card).3), (true, Some(said)));
}

/// The diffs and whether the card can be allowed, of an Antigravity `edit_file`.
fn edited(old: &str, new: &str) -> (String, bool) {
    let input = json!({"Path": "/a", "Target": old, "Replacement": new});
    let call = json!({"toolCallId": "c", "name": "edit_file", "rawInput": input});
    let card = card(&ask(&mut asked(&Antigravity), 0, call).events);
    let ChatAsk::Permission { files, .. } = &card.ask else {
        panic!("an approval");
    };
    (files[0].diff.clone(), card.complete)
}

#[test]
fn a_line_end_shows_also_against_nothing() {
    let marked = "@@\n-# \n\\ No newline at end of text\n";
    assert_eq!(edited("# ", ""), (marked.into(), true));
    assert_eq!(edited("# \n", ""), ("@@\n-# \n".into(), true));
    assert_ne!(edited("", "x").0, edited("", "x\n").0);
    for (old, new) in [("\n", ""), ("", "\n\n"), ("\r\n", "a"), ("a", "\n")] {
        assert!(!edited(old, new).1, "{old:?} to {new:?}");
    }
}

#[test]
fn a_written_out_character_is_not_the_character() {
    for (old, new) in [
        ("a\\u{202e}\nb", "a\u{202e}\nc"),
        ("a\\u{d}\nb\n", "a\r\nc\n"),
    ] {
        assert!(!edited(old, new).1, "{old:?} to {new:?}");
    }
    // Also in the diff of a whole file, whose last line has no end.
    let content = json!([{"type": "diff", "path": "/a",
        "oldText": "x\\u{202e}\ny\nz", "newText": "x\u{202e}\ny\nz"}]);
    let input = json!({"path": "/a"});
    let call = json!({"toolCallId": "c", "name": "edit", "rawInput": input, "content": content});
    assert!(!card(&ask(&mut asked(&OpenCode), 0, call).events).complete);
}

#[test]
fn only_a_known_field_is_silent_when_false() {
    let mut talk = asked(&OpenCode);
    let input = json!({"command": "ls", "sandbox": false, "background": false});
    let call = json!({"toolCallId": "c", "name": "shell", "rawInput": input});
    assert_eq!(
        parts(&card(&ask(&mut talk, 0, call).events)).3,
        Some("sandbox: false")
    );
}

#[test]
fn an_option_id_has_one_meaning() {
    let option = |id: &str, kind: &str| json!({"optionId": id, "kind": kind});
    let rows = [
        (
            json!([option("x", "allow_once"), option("x", "reject_once")]),
            false,
            cancelled(0),
        ),
        (
            json!([
                option("x", "allow_once"),
                option("x", "allow_always"),
                option("no", "reject_once")
            ]),
            false,
            selected(0, "no"),
        ),
        (
            json!([
                option("once", "allow_once"),
                option("x", "allow_always"),
                option("x", "reject_once")
            ]),
            true,
            cancelled(0),
        ),
    ];
    for (options, complete, refusal) in rows {
        let mut talk = asked(&OpenCode);
        let step = talk.line(&permission(json!(0), shell("c", "ls"), options.clone()));
        assert_eq!(card(&step.events).complete, complete, "{options}");
        let step = talk.feed(answer("g1-r1", RefuseAndStop));
        assert_eq!(sent(&step), [refusal], "{options}");
    }
}
