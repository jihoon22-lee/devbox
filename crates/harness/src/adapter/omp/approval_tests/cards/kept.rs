//! What is remembered of an answer, and what a cut card says.

use super::*;
use crate::adapter::omp::Omp;

/// A command that was asked and allowed for the conversation. Also the number of the write.
fn allowed_chat() -> (Drive, u64) {
    let mut drive = opened(Some("always-ask"));
    begin(&mut drive, "first", "bash", json!({"command": "ls"}));
    let line = select("u", "first", "Allow tool: bash", &options("bash"));
    fed(&mut drive, line);
    let sent = answer(&mut drive, "u", AllowChat).writes[0].id;
    (drive, sent)
}

#[test]
fn an_allowance_counts_once_its_write_is_confirmed() {
    for (written, said) in [(true, vec![]), (false, vec![unasked("bash")])] {
        let (mut drive, sent) = allowed_chat();
        drive.step(if written {
            Input::Wrote(sent)
        } else {
            Input::NotWritten(sent)
        });
        end(&mut drive, "first", false, json!({}));
        let steps = call(&mut drive, "bash", false, json!({}));
        assert_eq!(notices(&steps), said, "{written}");
    }
}

#[test]
fn a_cached_mode_is_not_always_ask() {
    let mut drive = opened(Some("always-ask-cached"));
    for tool in ["write", "edit"] {
        let steps = call(&mut drive, tool, false, json!({}));
        assert!(notices(&steps).is_empty(), "{tool}");
    }
}

/// omp asks about these in the mode `write` too, and about no write to files.
#[test]
fn an_unasked_write_beyond_this_computer_is_said_in_the_mode_write() {
    let move_to = |to: &str| json!({"path": "b", "edits": [{"op": "update", "rename": to}]});
    let write = |to: &str| json!({"path": to, "content": "x"});
    for (tool, args, said) in [
        ("write", write("proc://dev"), true),
        ("write", write("[SSH://host/x#1A2B]"), true),
        ("edit", move_to("ssh://host/x"), true),
        ("write", write("a"), false),
        ("write", write("app.db:users:1"), false),
        ("edit", move_to("c"), false),
        // Whether omp would have asked is not known.
        ("write", write("unknown://x"), false),
        ("write", json!({"content": "x"}), false),
    ] {
        let mut drive = opened(Some("write"));
        let expected: &[String] = if said { &[unasked(tool)] } else { &[] };
        assert_eq!(ran(&mut drive, tool, args.clone()), expected, "{args}");
        let mut drive = opened(Some("yolo"));
        assert!(ran(&mut drive, tool, args.clone()).is_empty(), "{args}");
    }
}

#[test]
fn a_cut_card_says_why_it_cannot_be_allowed() {
    let long = "x".repeat(100 * 1024);
    let card = card_of("edit", json!({"input": long}));
    assert_eq!((card.complete, &card.answers[..]), (false, &[Refuse][..]));
    let reason = shown(&card).3;
    assert!(reason.contains(UNTOLD), "{reason}");
    assert!(!reason.contains("계속 허용하면"), "{reason}");
}

#[test]
fn an_unasked_write_is_said_unless_omp_never_asks_about_it() {
    let long = long();
    let cases = [
        ("@/abs/at.txt", "x", true),
        ("app.db:users:1", "", true),
        (":/abs/co.txt", "x", true),
        ("[/abs/br.txt]", "x", true),
        (r"C:\omp97\win.txt", "x", true),
        // Its arguments are too long to be read again.
        ("a", &long, true),
        // omp asks before a write into a service.
        ("[proc://dev/kill]", "", true),
        ("proc://dev/kill", "", true),
        ("proc://dev", "x", true),
        // These it never asks about: its tier is `read`.
        ("agent://One", "hi", false),
        ("AGENT://One", "hi", false),
        ("local://plan.md", "x", false),
        ("[local://plan.md#1A2B]", "x", false),
        ("[local://a#b#1A2B]", "x", false),
        ("local:/plan.md", "x", false),
        ("/w/local://plan.md", "x", false),
        // Not read as one of them.
        ("agent:/One", "x", true),
        ("[local://plan.md", "x", true),
        ("[local://plan.md#no]", "x", true),
        ("[local://plan.md#1A2B#no]", "x", true),
        ("xy://a/local://plan.md", "x", true),
        ("file:///abs/x", "x", true),
        ("[file:///abs/x]", "x", true),
        ("unknown://x", "x", true),
        ("vault://v/a.md", "x", true),
        ("ssh://host/etc/hosts", "x", true),
        ("cfg://tools", "x", true),
        ("conflict://1", "x", true),
    ];
    for (path, content, said) in cases {
        let mut drive = opened(Some("always-ask"));
        let args = json!({"path": path, "content": content});
        let steps = [
            begin(&mut drive, "c", "write", args),
            end(&mut drive, "c", false, json!({})),
        ];
        let expected: &[String] = if said { &[unasked("write")] } else { &[] };
        assert_eq!(notices(&steps), expected, "{path}");
    }
}

#[test]
fn the_input_in_a_title_is_not_said_as_omps_description() {
    let mut drive = chat();
    begin(&mut drive, "c", "read", json!({"path": "a"}));
    let title = "Allow tool: read\nPath: a";
    let step = fed(&mut drive, select("u", "c", title, &options("read")));
    let reason = shown(request(&step).1).3.to_owned();
    assert_eq!(reason, KEEP_TOOL);
}

/// One finished call with these arguments and no question.
pub(super) fn ran(drive: &mut Drive, tool: &str, args: Value) -> Vec<String> {
    let steps = [
        begin(drive, "c", tool, args),
        end(drive, "c", false, json!({})),
    ];
    notices(&steps)
}

#[test]
fn an_unasked_edit_is_said_unless_omp_never_asks_about_its_files() {
    let cases = [
        (
            json!({"input": "@@:open local://plan.md\n@@:find\nq"}),
            false,
        ),
        (json!({"input": "\n@@:open local:/plan.md"}), false),
        (json!({"input": "@@:open [local://plan.md#1A2B]"}), false),
        (
            json!({"input": "@@:open \"local://a b\"\n@@:open agent://One"}),
            false,
        ),
        // One file that omp asks about is enough.
        (json!({"input": "@@:open local://a\n@@:open b"}), true),
        (json!({"input": "@@:open a"}), true),
        // Nothing is named, or it is said in another way.
        (json!({"input": "@@:find\nq"}), true),
        (json!({"input": "@@:open \"local://a"}), true),
        (
            json!({"input": "*** Begin Patch\n*** Update File: a\n@@:open local://b"}),
            true,
        ),
        (json!({"path": "a"}), true),
    ];
    for (args, said) in cases {
        let mut drive = opened(Some("always-ask"));
        let expected: &[String] = if said { &[unasked("edit")] } else { &[] };
        assert_eq!(ran(&mut drive, "edit", args.clone()), expected, "{args}");
        // The notice is said once, so a needless one would hide this.
        let then: &[String] = if said { &[] } else { &[unasked("bash")] };
        let ls = json!({"command": "ls"});
        assert_eq!(ran(&mut drive, "bash", ls), then, "{args}");
    }
}

/// A call that was asked and allowed for the conversation.
pub(super) fn allowed_call(tool: &str, args: Value) -> Drive {
    let mut drive = opened(Some("always-ask"));
    begin(&mut drive, "first", tool, args);
    let title = format!("Allow tool: {tool}");
    let line = select("u", "first", &title, &options(tool));
    fed(&mut drive, line);
    let sent = answer(&mut drive, "u", AllowChat).writes[0].id;
    drive.step(Input::Wrote(sent));
    end(&mut drive, "first", false, json!({}));
    drive
}

fn allowed_write(path: &str) -> Drive {
    allowed_call("write", json!({"path": path, "content": "x"}))
}

/// More than is kept of the arguments of a call.
fn long() -> String {
    "x".repeat(300 * 1024)
}

#[test]
fn an_allowance_for_files_does_not_reach_a_service() {
    let long = long();
    let elided = "x\n…[900 chars elided for RPC frame]\nx";
    for (allowed, path, content, said) in [
        ("a", "b", "x", false),
        ("a", "b", &long, false),
        ("a", "b", elided, false),
        ("a", "app.db:users:1", "x", false),
        ("a", "file:///abs/x", "x", false),
        ("a", "vault://v/a.md", "x", false),
        ("a", "conflict://1", "x", false),
        // Only `local` may have one slash: these are files with an odd name.
        ("a", "ssh:/host/x", "x", false),
        ("a", "proc:/dev", "x", false),
        ("a", "proc://dev/kill", "x", true),
        ("a", "proc://dev/kill", &long, true),
        ("a", "[PROC://dev]", "x", true),
        ("a", "ssh://host/etc/hosts", "x", true),
        ("a", "ssh://host/etc/hosts", &long, true),
        ("a", "[SSH://host/x#1A2B]", "x", true),
        // What cannot be placed is said.
        ("a", elided, "x", true),
        ("a", "a\u{fffd}", "x", true),
        ("a", "/w/ssh://host/x", "x", true),
        ("a", "@ssh://host/x", "x", true),
        ("a", " ssh://host/x", "x", true),
        ("a", "cfg://tools", "x", true),
        ("a", "unknown://x", "x", true),
        ("proc://dev", "proc://other", "x", false),
        ("proc://dev", "ssh://host/x", "x", false),
        ("proc://dev", "a", "x", true),
        ("proc://dev", "unknown://x", "x", true),
        // omp's own allowance reaches less than what the card had to say of it.
        ("unknown://x", "ssh://host/x", "x", true),
        ("unknown://x", "a", "x", true),
        ("unknown://x", "unknown://y", "x", false),
    ] {
        let mut drive = allowed_write(allowed);
        let expected: &[String] = if said { &[unasked("write")] } else { &[] };
        let args = json!({"path": path, "content": content});
        let start: String = path.chars().take(40).collect();
        let what = format!("{allowed} {start} {}", content.len());
        assert_eq!(ran(&mut drive, "write", args), expected, "{what}");
    }
}

#[test]
fn an_allowance_to_edit_files_does_not_reach_a_service() {
    let long = long();
    let open = |paths: &[&str]| {
        let blocks = paths
            .iter()
            .map(|path| format!("@@:open {path}\n@@:find\n{long}\n"));
        json!({"input": blocks.collect::<String>()})
    };
    let move_to = |to: Value| json!({"path": "b", "edits": [{"op": "update", "rename": to}]});
    for (args, said) in [
        (open(&["b"]), false),
        (open(&["b", "c"]), false),
        (
            json!({"path": "b", "old_string": "x", "new_string": "y"}),
            false,
        ),
        (move_to("c".into()), false),
        (move_to(Value::Null), false),
        (open(&["\"b c\""]), false),
        (open(&["\"b c"]), true),
        (open(&["\"ssh://host/x y\""]), true),
        (open(&["b", "ssh://host/x"]), true),
        (open(&["b", "[proc://dev]"]), true),
        (
            json!({"path": "ssh://host/x", "old_string": "x", "new_string": "y"}),
            true,
        ),
        (move_to("ssh://host/x".into()), true),
        (move_to(json!(["c"])), true),
        (
            json!({"input": "*** Begin Patch\n*** Update File: b"}),
            true,
        ),
        (json!({"path": "b", "input": "[b#1A2B]"}), true),
    ] {
        let mut drive = allowed_call("edit", json!({"input": "@@:open a\n@@:find\nq"}));
        let expected: &[String] = if said { &[unasked("edit")] } else { &[] };
        let what: String = args.to_string().chars().take(60).collect();
        assert_eq!(ran(&mut drive, "edit", args), expected, "{what}");
    }
}

#[test]
fn a_call_kept_without_its_reach_is_said() {
    let mut drive = allowed_write("a");
    begin(
        &mut drive,
        "c",
        "write",
        json!({"path": "b", "content": "x"}),
    );
    let saved = drive.adapter.save();
    let state = saved.state.replace(r#","tier":"files""#, "");
    assert_ne!(state, saved.state);
    drive.adapter = Omp.load(&Saved { state, ..saved }).expect("an old state");
    let ended = end(&mut drive, "c", false, json!({}));
    assert_eq!(notices(&[ended]), [unasked("write")]);
}

#[test]
fn an_allowance_reaches_a_command_too_long_to_be_read_again() {
    let (mut drive, sent) = allowed_chat();
    drive.step(Input::Wrote(sent));
    end(&mut drive, "first", false, json!({}));
    let command = json!({"command": long()});
    assert!(ran(&mut drive, "bash", command).is_empty());
}

#[test]
fn an_allowance_kept_as_the_tool_alone_does_not_count() {
    let loaded = |saved: Saved, now: &str, before: &str| {
        assert!(saved.state.contains(now), "{}", saved.state);
        let state = saved.state.replace(now, before);
        Omp.load(&Saved { state, ..saved }).expect("an old state")
    };
    let b = json!({"path": "b", "content": "x"});

    let mut drive = allowed_write("a");
    let saved = drive.adapter.save();
    drive.adapter = loaded(
        saved,
        r#""allowed":["write files"]"#,
        r#""allowed":["write"]"#,
    );
    assert_eq!(ran(&mut drive, "write", b.clone()), [unasked("write")]);

    // Also when the card was still open then.
    let mut drive = opened(Some("always-ask"));
    begin(&mut drive, "first", "write", b.clone());
    let line = select("u", "first", "Allow tool: write", &options("write"));
    fed(&mut drive, line);
    let saved = drive.adapter.save();
    drive.adapter = loaded(saved, r#""kept":"write files""#, r#""tool":"write""#);
    let sent = answer(&mut drive, "u", AllowChat).writes[0].id;
    drive.step(Input::Wrote(sent));
    end(&mut drive, "first", false, json!({}));
    assert_eq!(ran(&mut drive, "write", b), [unasked("write")]);
}
