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
    let long = "x".repeat(300 * 1024);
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
fn ran(drive: &mut Drive, tool: &str, args: Value) -> Vec<String> {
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

/// A `write` that was asked and allowed for the conversation.
fn allowed_write(path: &str) -> Drive {
    let mut drive = opened(Some("always-ask"));
    let args = json!({"path": path, "content": "x"});
    begin(&mut drive, "first", "write", args);
    let line = select("u", "first", "Allow tool: write", &options("write"));
    fed(&mut drive, line);
    let sent = answer(&mut drive, "u", AllowChat).writes[0].id;
    drive.step(Input::Wrote(sent));
    end(&mut drive, "first", false, json!({}));
    drive
}

#[test]
fn an_allowance_for_files_does_not_reach_a_service() {
    let to = |path: &str| json!({"path": path, "content": "x"});
    for (allowed, path, said) in [
        ("a", "b", false),
        ("a", "proc://dev/kill", true),
        ("a", "[PROC://dev]", true),
        ("proc://dev", "proc://other", false),
        ("proc://dev", "a", true),
    ] {
        let mut drive = allowed_write(allowed);
        let expected: &[String] = if said { &[unasked("write")] } else { &[] };
        assert_eq!(
            ran(&mut drive, "write", to(path)),
            expected,
            "{allowed} {path}"
        );
    }
}

#[test]
fn an_allowance_reaches_a_command_too_long_to_be_read_again() {
    let (mut drive, sent) = allowed_chat();
    drive.step(Input::Wrote(sent));
    end(&mut drive, "first", false, json!({}));
    let long = json!({"command": "x".repeat(300 * 1024)});
    assert!(ran(&mut drive, "bash", long).is_empty());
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
