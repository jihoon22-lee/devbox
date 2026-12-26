//! What a tool did, as omp's calls and results say it.

use super::items::numbered;
use super::open_tests::Drive;
use super::turn_tests::read::{chat, fed, reads, recorded};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

const WORK: &str = "/fixture/1/a/b/work";

/// A conversation in which omp runs: a call comes only within a run.
fn running() -> Drive {
    let mut drive = chat();
    fed(&mut drive, json!({"type": "agent_start"}));
    drive
}

fn started(drive: &mut Drive, name: &str, args: Value) -> Vec<Event> {
    let line = json!({"type": "tool_execution_start", "toolCallId": name, "toolName": name,
        "args": args});
    fed(drive, line).events
}

fn ended(drive: &mut Drive, name: &str, details: Value) -> Vec<Event> {
    let line = json!({"type": "tool_execution_end", "toolCallId": name, "toolName": name,
        "result": {"content": [{"type": "text", "text": "ran"}], "details": details},
        "isError": false});
    fed(drive, line).events
}

fn body(events: &[Event]) -> &ChatItemBody {
    match events {
        [Event::Item(update)] => &update.body,
        other => panic!("{other:?}"),
    }
}

#[test]
fn what_a_tool_did_is_not_shown_as_something_else() {
    let mut drive = running();
    let events = started(&mut drive, "bash", json!({"command": "echo a\rls"}));
    let ChatItemBody::Command {
        command, folder, ..
    } = body(&events)
    else {
        panic!("{events:?}");
    };
    assert_eq!(command, "echo a\\u{d}ls");
    assert_eq!(folder.as_deref(), Some("/w"));

    let input = "@@:open a.txt\n@@:find\nx\n@@:open \"\\u202egpj b\"\n@@:find\ny\n@@:open a.txt\n";
    let events = started(&mut drive, "edit", json!({"input": input}));
    let ChatItemBody::Files { files, .. } = body(&events) else {
        panic!("{events:?}");
    };
    let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["/w/a.txt", "/w/\\u{202e}gpj b"]);

    let events = started(
        &mut drive,
        "write",
        json!({"path": "proc://dev/kill", "content": ""}),
    );
    let ChatItemBody::Tool { name, .. } = body(&events) else {
        panic!("{events:?}");
    };
    assert_eq!(name, "write");

    started(&mut drive, "deploy", json!({}));
    let events = ended(
        &mut drive,
        "deploy",
        json!({"path": "/w/a.txt", "diff": "+1|x"}),
    );
    let ChatItemBody::Tool { name, output, .. } = body(&events) else {
        panic!("{events:?}");
    };
    assert_eq!((name.as_str(), output.text.as_str()), ("deploy", "ran"));

    assert!(started(&mut drive, "ask", json!({"questions": []})).is_empty());
}

#[test]
fn numbered_lines_become_a_diff() {
    assert_eq!(
        numbered(" 1|one\n-2|two\n+2|TWO"),
        "@@ -1,2 +1,2 @@\n one\n-two\n+TWO\n"
    );
    assert_eq!(numbered("+1|a|b"), "@@ -0,0 +1,1 @@\n+a|b\n");
    assert_eq!(
        numbered("-5|x\n-6|y\n 7|z\n-20|q\n+18|Q"),
        "@@ -5,3 +5,1 @@\n-x\n-y\n z\n@@ -20,1 +18,1 @@\n-q\n+Q\n"
    );
    assert_eq!(
        numbered(" 1|a\n…\n 9|b"),
        "@@ -1,1 +1,1 @@\n a\n@@ -9,1 +9,1 @@\n b\n"
    );
    // A change of nothing but the line ending does not look like none.
    assert_eq!(numbered("-1|a\r\n+1|a"), "@@ -1,1 +1,1 @@\n-a\r\n+a\n");
    let mut drive = running();
    started(&mut drive, "edit", json!({"input": "@@:open a.txt"}));
    let events = ended(
        &mut drive,
        "edit",
        json!({"path": "/w/a.txt", "diff": "-1|a\r\n+1|a\u{1b}[8m"}),
    );
    let [(_, _, diff)] = &diffs(body(&events))[..] else {
        panic!("one file");
    };
    assert_eq!(*diff, "@@ -1,1 +1,1 @@\n-a\\u{d}\n+a\\u{1b}[8m\n");
    assert_eq!(numbered(""), "");
    assert_eq!(numbered("no number"), "");
}

fn diffs(body: &ChatItemBody) -> Vec<(&str, &ChatFileChange, &str)> {
    let ChatItemBody::Files { files, .. } = body else {
        panic!("{body:?}");
    };
    files
        .iter()
        .map(|file| (file.path.as_str(), &file.change, file.diff.as_str()))
        .collect()
}

fn heads(diff: &str) -> Vec<&str> {
    diff.lines().filter(|line| line.starts_with("@@")).collect()
}

#[test]
fn each_call_reads_as_recorded() {
    let files = |names: &[&str]| {
        let files: Vec<String> = names
            .iter()
            .map(|name| format!("{WORK}/{name} Edit \"\""))
            .collect();
        format!("files {} Running", files.join(", "))
    };
    let replay = reads(
        "edit",
        false,
        &[
            (26, &[&format!("a open {}", files(&["a.txt", "b.txt"]))]),
            (27, &[]),
            (
                28,
                &[&format!(
                    "a closed files {WORK}/a.txt Edit \"@@ -1,3 +1,4 @@\\n one\\n-two\\n+TWO\\n+2\\n three\\n\", {WORK}/b.txt Edit \"@@ -1,1 +1,1 @@\\n-bee\\n+BEE\\n\" Done"
                )],
            ),
            (39, &[&format!("b open {}", files(&["missing.txt"]))]),
            (
                40,
                &[
                    "b closed tool edit {\"input\":\"@@:open missing.txt…\"} \"File not found: missing.txt\" Failed",
                ],
            ),
            (51, &["c open tool read … \"\" Running"]),
            (52, &["c closed tool read … \"one\\nTWO\\n2\\nthree\" Done"]),
            (63, &["d open tool grep … \"\" Running"]),
            (64, &["d closed tool grep … Done"]),
            // The recorded statistics reply verifies the session of the end at 77.
            (77, &[]),
            (79, &["end Completed"]),
        ],
    );
    drop(replay);

    let replay = reads(
        "edit_long",
        false,
        &[(20, &[&format!("a open {}", files(&["long.txt"]))])],
    );
    let [(path, _, diff)] = &diffs(body(replay.at(22)))[..] else {
        panic!("one file");
    };
    assert_eq!(*path, format!("{WORK}/long.txt"));
    assert_eq!(
        heads(diff),
        ["@@ -3,6 +3,5 @@", "@@ -38,5 +37,6 @@", "@@ -58,3 +58,3 @@"]
    );
    assert_eq!(
        diffs(body(replay.at(33)))
            .iter()
            .map(|file| file.0)
            .collect::<Vec<_>>(),
        [format!("{WORK}/noend.txt"), format!("{WORK}/old.txt")]
    );
    let diff: Vec<&str> = diffs(body(replay.at(34))).iter().map(|f| f.2).collect();
    assert_eq!(
        diff,
        [
            "@@ -1,2 +1,2 @@\n n1\n-n2\n+N2\n",
            "@@ -1,3 +1,2 @@\n-o1\n o2\n o3\n"
        ]
    );

    let replay = reads("edit_patch", false, &[]);
    let ChatItemBody::Tool { name, input, .. } = body(replay.at(20)) else {
        panic!("{:?}", replay.at(20));
    };
    let args = recorded("edit_patch", 20)["args"].to_string();
    assert_eq!((name.as_str(), input.as_str()), ("edit", args.as_str()));
    let path = |name: &str| format!("{WORK}/{name}");
    let moved = ChatFileChange::Move {
        to: path("sub/moved.txt"),
    };
    assert_eq!(
        diffs(body(replay.at(22))),
        [
            (
                path("made.txt").as_str(),
                &ChatFileChange::Add,
                "@@ -0,0 +1,2 @@\n+m1\n+m2\n"
            ),
            (
                path("old.txt").as_str(),
                &moved,
                "@@ -1,3 +1,3 @@\n o1\n-o2\n+O2\n o3\n"
            ),
            (
                path("gone.txt").as_str(),
                &ChatFileChange::Delete,
                "@@ -1,2 +0,0 @@\n-g1\n-g2\n"
            ),
        ]
    );
    assert!(matches!(body(replay.at(33)), ChatItemBody::Tool { .. }));
    let [(_, _, diff)] = &diffs(body(replay.at(35)))[..] else {
        panic!("one file");
    };
    assert_eq!(heads(diff), ["@@ -2,7 +2,7 @@", "@@ -38,7 +38,6 @@"]);

    reads(
        "exit_codes",
        false,
        &[
            (
                23,
                &[
                    "a closed command … \"out\\n\\n\\n[ended by exit/errexit]\\n\\n[exit code 3]\" Some(3) Failed",
                ],
            ),
            (39, &["b closed command … Some(1) Failed"]),
            (
                54,
                &[&format!(
                    "c closed command \"pwd\" \"{WORK}\\n\" Some(0) Done"
                )],
            ),
            (81, &["d closed command … Some(127) Failed"]),
            (95, &["e closed command … Some(137) Failed"]),
            (108, &["end Completed"]),
        ],
    );

    let replay = reads("big_output", false, &[]);
    let [Event::Item(update)] = replay.at(73) else {
        panic!("{:?}", replay.at(73));
    };
    let ChatItemBody::Command {
        output,
        exit_code,
        status,
        ..
    } = &update.body
    else {
        panic!("{:?}", update.body);
    };
    assert_eq!(
        (output.left_out, *exit_code, *status),
        (254_898, Some(0), ItemStatus::Done)
    );

    reads(
        "service",
        false,
        &[
            (20, &["a open command \"exec sleep 300\" \"\" None Running"]),
            (
                23,
                &["a closed command \"exec sleep 300\" \"dev: running pid=164\" None Done"],
            ),
            (54, &["b += \"up\\n\""]),
            (
                57,
                &[
                    "b closed command … \"up\\n\\n\\nBackground jobs from this command:\\n…\" Some(0) Done",
                ],
            ),
        ],
    );
    reads(
        "service_ends",
        false,
        &[
            (
                21,
                &["a closed command … \"short: running pid=159\" None Done"],
            ),
            (34, &["end Completed"]),
            (36, &["turn Tool"]),
            (
                38,
                &["b closed notice Info Tool Supervised process short failed with exit code 3."],
            ),
            (46, &["end Completed"]),
        ],
    );
    let echo = "tool mcp__tsrv_echo_it {\"text\":\"direct\"}";
    reads(
        "mcp",
        false,
        &[
            (20, &[&format!("a open {echo} \"\" Running")]),
            (23, &[&format!("a closed {echo} \"echo: direct\" Done")]),
        ],
    );
}

#[test]
fn a_failed_edit_says_why() {
    let mut drive = running();
    let input = json!({"input": "@@:open a.txt\n@@:find\nx"});
    started(&mut drive, "edit", input);
    let line = json!({"type": "tool_execution_end", "toolCallId": "edit", "toolName": "edit",
        "result": {"content": [{"type": "text", "text": "no such line"}],
            "details": {"perFileResults": [{"path": "/w/a.txt", "diff": "-1|x", "op": "update"}]}},
        "isError": true});
    let events = fed(&mut drive, line).events;
    let ChatItemBody::Tool { output, status, .. } = body(&events) else {
        panic!("{events:?}");
    };
    assert_eq!(
        (output.text.as_str(), *status),
        ("no such line", ItemStatus::Failed)
    );
}

#[test]
fn an_open_call_is_closed_by_its_message() {
    let mut drive = running();
    fed(&mut drive, recorded("edit", 26));
    let events = fed(&mut drive, recorded("edit", 30)).events;
    let mut other = chat();
    fed(&mut other, recorded("edit", 26));
    let ended = fed(&mut other, recorded("edit", 28)).events;
    assert_eq!(body(&events), body(&ended));
    assert_eq!(diffs(body(&events)).len(), 2);
}

#[test]
fn the_state_holds_nothing_that_was_said() {
    let mut drive = running();
    super::turn_tests::read::instruct(&mut drive, "i1", "secret instruction");
    fed(&mut drive, json!({"type": "agent_start"}));
    let piece = json!({"type": "message_update", "assistantMessageEvent":
        {"type": "text_delta", "contentIndex": 0, "delta": "secret answer"}});
    fed(&mut drive, piece);
    let saved = drive.adapter.save().state;
    assert!(!saved.contains("secret"), "{saved}");
}

#[test]
fn an_edit_outside_the_folder_is_not_drawn_inside() {
    for (named, shown) in [
        ("@/abs/a", "/abs/a"),
        ("[/abs/a]", "/abs/a"),
        ("[/abs/a#b#1A2B]", "/abs/a#b"),
        ("[@/abs/a#1A2B]", "/abs/a"),
        ("@~/a", "~/a"),
        ("@file:///abs/a", "@file:///abs/a"),
        (r"C:\omp97\win.txt", r"C:\omp97\win.txt"),
        ("[a.txt#1A2B]", "/w/a.txt"),
        // Names of files in the folder.
        ("@a.txt", "/w/@a.txt"),
        ("@[/abs/a]", "/w/@[/abs/a]"),
        ("[a.txt#no]", "/w/[a.txt#no]"),
        ("[a.txt", "/w/[a.txt"),
        ("[]", "/w/[]"),
    ] {
        let mut drive = running();
        let input = format!("@@:open {named}\n@@:find\nx");
        let events = started(&mut drive, "edit", json!({"input": input}));
        let files = [(shown, &ChatFileChange::Edit, "")];
        assert_eq!(diffs(body(&events)), files, "{named}");
    }
}
