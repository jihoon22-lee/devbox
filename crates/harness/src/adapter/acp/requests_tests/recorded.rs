//! The recorded traces.

use super::*;
use crate::adapter::acp::replay::{Replay, replay_from};

/// What one event says, as far as the table of the plan does. `None` for what it leaves out.
fn told(event: &Event) -> Option<String> {
    Some(match event {
        Event::Item(item) => match &item.body {
            ChatItemBody::Request(card) => {
                let ChatAsk::Permission {
                    action,
                    subject,
                    files,
                    reason,
                    ..
                } = &card.ask
                else {
                    panic!("an approval");
                };
                let mut said = format!("{} {action:?} {:?}", card.id, card.answers);
                if !subject.is_empty() {
                    said += &format!(" {subject:?}");
                }
                for file in files {
                    said += &format!(" {:?} {} {:?}", file.change, file.path, file.diff);
                }
                if let Some(reason) = reason {
                    said += &format!(" reason {reason:?}");
                }
                if let Some(about) = &card.about {
                    said += &format!(" about {about}");
                }
                assert!(card.complete, "{said}");
                said
            }
            ChatItemBody::Command {
                command,
                status,
                output,
                exit_code,
                ..
            } => match status {
                ItemStatus::Running => format!("Command {command:?}"),
                _ => format!(
                    "Command {status:?} {command:?} {:?} {exit_code:?}",
                    output.text
                ),
            },
            ChatItemBody::Files { files, status, .. } => {
                let mut said = format!("Files {status:?}");
                for file in files {
                    said += &format!(" {:?} {} {:?}", file.change, file.path, file.diff);
                }
                said
            }
            ChatItemBody::Tool {
                name,
                server,
                status,
                output,
                ..
            } => format!(
                "Tool {status:?} {name} {} {:?}",
                server.as_deref().unwrap_or("-"),
                output.text
            ),
            ChatItemBody::Notice { code, text, .. } => {
                format!("{code:?} {text} turn {:?}", item.turn)
            }
            _ => return None,
        },
        Event::RequestClosed { request } => format!("closed {request}"),
        Event::TurnEnded { end, .. } => format!("end {end:?}"),
        Event::Tokens(count) => format!(
            "tokens {} {} {} {}",
            count.input, count.output, count.cache_read, count.cache_write
        ),
        Event::Accepted { .. } => "Accepted".into(),
        _ => return None,
    })
}

/// A line and what it tells.
type Row = (usize, &'static [&'static str]);

/// A trace, the line of the opening request it follows when the first one is not meant, and what
/// its lines tell.
type Trace = (&'static Traced, &'static str, Option<usize>, Vec<Row>);

fn rows() -> Vec<Trace> {
    vec![
        (
            &OPENCODE,
            "05-permissions",
            None,
            vec![
                (9, &["Command \"touch m-once\""]),
                (
                    10,
                    &["g1-r1 Command [AllowOnce, RefuseAndStop] \"touch m-once\" about g1-t1/1"],
                ),
                (11, &["closed g1-r1"]),
                (
                    13,
                    &["Command Done \"touch m-once\" \"(no output, exit code 0)\" Some(0)"],
                ),
                (21, &["closed g1-r2"]),
                (
                    22,
                    &[
                        "Command Refused \"touch m-reject\" \"The user declined this tool call\" None",
                    ],
                ),
                (24, &["tokens 3012 60 0 0", "end Interrupted"]),
                (52, &["Command \"touch two-a\""]),
                (53, &["Command \"touch two-b\""]),
                (
                    54,
                    &["g1-r6 Command [AllowOnce, RefuseAndStop] \"touch two-a\" about g1-t6/1"],
                ),
                (55, &["closed g1-r6"]),
                (56, &[]),
                (
                    57,
                    &["Command Refused \"touch two-a\" \"The user declined this tool call\" None"],
                ),
                (
                    58,
                    &["Command Stopped \"touch two-b\" \"Tool execution interrupted\" None"],
                ),
                (61, &["tokens 7066 140 0 0", "end Interrupted"]),
                (
                    64,
                    &[
                        "Files Running Write /fixture/1/work/new.txt \"@@ -0,0 +1,1 @@\\n+hello\\n\"",
                    ],
                ),
                (
                    65,
                    &[
                        "Files Running Add /fixture/1/work/new.txt \"@@ -0,0 +1,1 @@\\n+hello\\n\"",
                        "g1-r7 Files [AllowOnce, RefuseAndStop] Add /fixture/1/work/new.txt \
                         \"@@ -0,0 +1,1 @@\\n+hello\\n\" about g1-t7/1",
                    ],
                ),
                (66, &["closed g1-r7"]),
                (
                    67,
                    &["Files Done Add /fixture/1/work/new.txt \"@@ -0,0 +1,1 @@\\n+hello\\n\""],
                ),
            ],
        ),
        (
            &OPENCODE,
            "13-ask-everything",
            None,
            vec![
                (
                    9,
                    &[
                        "Files Running Write /fixture/1/work/a.txt \"@@ -0,0 +1,3 @@\\n+one\\n+two\\n+three\\n\"",
                    ],
                ),
                (
                    10,
                    &[
                        "Files Running Add /fixture/1/work/a.txt \"@@ -0,0 +1,3 @@\\n+one\\n+two\\n+three\\n\"",
                        "g1-r1 Files [AllowOnce, RefuseAndStop] Add /fixture/1/work/a.txt \"@@ -0,0 +1,3 @@\\n+one\\n+two\\n+three\\n\" about g1-t1/1",
                    ],
                ),
                (
                    12,
                    &[
                        "Files Done Add /fixture/1/work/a.txt \"@@ -0,0 +1,3 @@\\n+one\\n+two\\n+three\\n\"",
                    ],
                ),
                (
                    18,
                    &["Files Running Edit /fixture/1/work/a.txt \"@@\\n-two\\n+TWO\\n\""],
                ),
                (
                    19,
                    &[
                        "Files Running Edit /fixture/1/work/a.txt \"@@ -1,3 +1,3 @@\\n one\\n-two\\n+TWO\\n three\\n\"",
                        "g1-r2 Files [AllowOnce, RefuseAndStop] Edit /fixture/1/work/a.txt \"@@ -1,3 +1,3 @@\\n one\\n-two\\n+TWO\\n three\\n\" about g1-t2/1",
                    ],
                ),
                (
                    28,
                    &[
                        "g1-r3 Files [AllowOnce, RefuseAndStop] Edit /fixture/1/work/a.txt \"@@\\n-nothere\\n+x\\n\" about g1-t3/1",
                    ],
                ),
                (
                    30,
                    &["Files Failed Edit /fixture/1/work/a.txt \"@@\\n-nothere\\n+x\\n\""],
                ),
                (
                    36,
                    &[
                        "Files Running Write /fixture/1/work/a.txt \"@@ -0,0 +1,2 @@\\n+one\\n+zwei\\n\"",
                    ],
                ),
                (
                    37,
                    &[
                        "Files Running Edit /fixture/1/work/a.txt \"@@ -1,3 +1,2 @@\\n one\\n-TWO\\n-three\\n+zwei\\n\"",
                        "g1-r4 Files [AllowOnce, RefuseAndStop] Edit /fixture/1/work/a.txt \"@@ -1,3 +1,2 @@\\n one\\n-TWO\\n-three\\n+zwei\\n\" about g1-t4/1",
                    ],
                ),
                (
                    46,
                    &[
                        "g1-r5 Tool [AllowOnce, RefuseAndStop] \"read\\n{\\n  \\\"path\\\": \\\"/fixture/1/work/a.txt\\\"\\n}\" about g1-t5/1",
                    ],
                ),
                (
                    55,
                    &[
                        "g1-r6 Tool [AllowOnce, RefuseAndStop] \"grep\\n{\\n  \\\"pattern\\\": \\\"zwei\\\"\\n}\" about g1-t6/1",
                    ],
                ),
                (
                    64,
                    &[
                        "g1-r7 Tool [AllowOnce, RefuseAndStop] \"glob\\n{\\n  \\\"pattern\\\": \\\"*.txt\\\"\\n}\" about g1-t7/1",
                    ],
                ),
                (72, &[]),
                (
                    73,
                    &[
                        "Tool Failed todowrite - \"No tool named \\\"todowrite\\\" is currently available. Please use a tool from the available tool list.\"",
                    ],
                ),
                (
                    80,
                    &[
                        "g1-r8 Tool [AllowOnce, RefuseAndStop] \"webfetch\\n{\\n  \\\"url\\\": \\\"http://127.0.0.1:39743/x\\\"\\n}\" about g1-t9/1",
                    ],
                ),
            ],
        ),
        (
            &OPENCODE,
            "02-trust-disabled",
            None,
            vec![
                (
                    20,
                    &[
                        "Files Running Add /fixture/1/gp/repo/sub/n.cwd \"@@ -0,0 +1,1 @@\\n+x\\n\\\\ No newline at end of file\\n\"",
                        "g1-r1 Files [AllowOnce, RefuseAndStop] Add /fixture/1/gp/repo/sub/n.cwd \"@@ -0,0 +1,1 @@\\n+x\\n\\\\ No newline at end of file\\n\" about g1-t1/1",
                    ],
                ),
                (
                    24,
                    &[
                        "Files Running Add /fixture/1/gp/repo/sub/n.root \"@@ -0,0 +1,1 @@\\n+x\\n\\\\ No newline at end of file\\n\"",
                        "g1-r2 Files [AllowOnce, RefuseAndStop] Add /fixture/1/gp/repo/sub/n.root \"@@ -0,0 +1,1 @@\\n+x\\n\\\\ No newline at end of file\\n\" about g1-t1/3",
                    ],
                ),
                (
                    27,
                    &[
                        "Files Running Add /fixture/1/gp/repo/sub/n.gp \"@@ -0,0 +1,1 @@\\n+x\\n\\\\ No newline at end of file\\n\"",
                        "g1-r3 Files [AllowOnce, RefuseAndStop] Add /fixture/1/gp/repo/sub/n.gp \"@@ -0,0 +1,1 @@\\n+x\\n\\\\ No newline at end of file\\n\" about g1-t1/5",
                    ],
                ),
                (
                    34,
                    &[
                        "g1-r4 Command [AllowOnce, RefuseAndStop] \"echo env=$PLANTED_CWD/$PLANTED_ROOT/$PLANTED_GP\" about g1-t1/7",
                    ],
                ),
                (
                    37,
                    &[
                        "Command Done \"echo env=$PLANTED_CWD/$PLANTED_ROOT/$PLANTED_GP\" \"env=//\\n\" Some(0)",
                    ],
                ),
                (40, &["tokens 2012 40 0 0", "end Completed"]),
            ],
        ),
        (
            &OPENCODE,
            "08-approval-env-content",
            None,
            vec![
                (
                    10,
                    &["g1-r1 Command [AllowOnce, RefuseAndStop] \"touch ran\" about g1-t1/1"],
                ),
                (
                    13,
                    &["Command Done \"touch ran\" \"(no output, exit code 0)\" Some(0)"],
                ),
            ],
        ),
        (
            &ANTIGRAVITY,
            "05-permissions",
            None,
            vec![
                (9, &["Accepted", "Command \"touch m-shape\""]),
                (
                    10,
                    &["g1-r1 Command [AllowOnce, RefuseAndStop] \"touch m-shape\" about g1-t1/1"],
                ),
                (11, &["closed g1-r1"]),
                (13, &["Command Done \"touch m-shape\" \"\" Some(0)"]),
                (22, &["closed g1-r2"]),
                (24, &["Command Refused \"touch m-reject\" \"\" None"]),
                (25, &["tokens 3009 60 0 0", "end Interrupted"]),
                (53, &["Accepted", "Command \"touch two-a\""]),
                (54, &["Command \"touch two-b\""]),
                (
                    56,
                    &["g1-r6 Command [AllowOnce, RefuseAndStop] \"touch two-a\" about g1-t6/1"],
                ),
                (
                    58,
                    &["g1-r7 Command [AllowOnce, RefuseAndStop] \"touch two-b\" about g1-t6/2"],
                ),
                (60, &["closed g1-r6", "closed g1-r7"]),
                (
                    62,
                    &[
                        "Command Refused \"touch two-a\" \"permission check failed for command \\\"touch two-a\\\": user denied permission to run command:\\ntouch two-a\\nDo not attempt to circumvent this denial by rephrasing the command, using alternative tools/scripts (e.g. python, sh, curl), or accessing the same target resource. Proceed without performing this action.\" None",
                    ],
                ),
                (63, &["Command Stopped \"touch two-b\" \"\" None"]),
                (64, &["tokens 7059 140 0 0", "end Interrupted"]),
                (
                    68,
                    &[
                        "Accepted",
                        "Files Running Add /fixture/1/work/new.txt \"@@ -0,0 +1,1 @@\\n+hello\\n\"",
                    ],
                ),
                (
                    70,
                    &[
                        "g1-r8 Files [AllowOnce, RefuseAndStop] Add /fixture/1/work/new.txt \"@@ -0,0 +1,1 @@\\n+hello\\n\" about g1-t7/1",
                    ],
                ),
                (
                    73,
                    &["Files Done Add /fixture/1/work/new.txt \"@@ -0,0 +1,1 @@\\n+hello\\n\""],
                ),
                (82, &["closed g1-r9"]),
                (
                    83,
                    &[
                        "Files Refused Add /fixture/1/outside/o.txt \"@@ -0,0 +1,1 @@\\n+x\\n\\\\ No newline at end of file\\n\"",
                    ],
                ),
                (84, &["tokens 10125 200 0 0", "end Interrupted"]),
            ],
        ),
        (
            &ANTIGRAVITY,
            "05-write-permissions",
            None,
            vec![
                (
                    11,
                    &[
                        "g1-r1 Files [AllowOnce, RefuseAndStop] Add /fixture/1/work/new.txt \"@@ -0,0 +1,1 @@\\n+hello\\n\" about g1-t1/1",
                    ],
                ),
                (
                    23,
                    &[
                        "g1-r2 Files [AllowOnce, RefuseAndStop] Add /fixture/1/outside/o.txt \"@@ -0,0 +1,1 @@\\n+x\\n\\\\ No newline at end of file\\n\" about g1-t2/1",
                    ],
                ),
                (32, &["Accepted", "Tool Running read_file - \"\""]),
                (
                    34,
                    &[
                        "g1-r3 Tool [AllowOnce, RefuseAndStop] \"read_file\\n{\\n  \\\"Path\\\": \\\"/fixture/1/outside/r.txt\\\"\\n}\" about g1-t3/1",
                    ],
                ),
                (
                    37,
                    &["Tool Done read_file - \"Showing lines 1-1 of 1\\noutside-secret\""],
                ),
            ],
        ),
        (
            &ANTIGRAVITY,
            "13-edits",
            None,
            vec![
                (
                    9,
                    &[
                        "Accepted",
                        "Files Running Edit /fixture/1/work/a.txt \"@@\\n-two\\n+TWO\\n\"",
                    ],
                ),
                (
                    11,
                    &[
                        "g1-r1 Files [AllowOnce, RefuseAndStop] Edit /fixture/1/work/a.txt \"@@\\n-two\\n+TWO\\n\" reason \"같은 글이 여러 곳에 있으면 모두 바꿉니다.\" about g1-t1/1",
                    ],
                ),
                (
                    14,
                    &[
                        "Files Done Edit /fixture/1/work/a.txt \"@@ -1,5 +1,5 @@\\n one\\n-two\\n+TWO\\n three\\n four\\n five\\n\"",
                    ],
                ),
                (
                    23,
                    &[
                        "g1-r2 Files [AllowOnce, RefuseAndStop] Edit /fixture/1/work/a.txt \"@@\\n-three\\n+3\\n@@\\n-nine\\n+9\\n\" reason \"같은 글이 여러 곳에 있으면 모두 바꿉니다.\" about g1-t2/1",
                    ],
                ),
                (
                    33,
                    &[
                        "g1-r3 Files [AllowOnce, RefuseAndStop] Edit /fixture/1/work/a.txt \"@@\\n-nothere\\n+z\\n\" reason \"같은 글이 여러 곳에 있으면 모두 바꿉니다.\" about g1-t3/1",
                    ],
                ),
                (
                    35,
                    &["Files Failed Edit /fixture/1/work/a.txt \"@@\\n-nothere\\n+z\\n\""],
                ),
                (
                    41,
                    &[
                        "Accepted",
                        "Files Running Write /fixture/1/work/b.txt \"@@ -0,0 +1,1 @@\\n+new\\n\"",
                    ],
                ),
                (
                    43,
                    &[
                        "g1-r4 Files [AllowOnce, RefuseAndStop] Write /fixture/1/work/b.txt \"@@ -0,0 +1,1 @@\\n+new\\n\" reason \"같은 이름의 파일이 있으면 통째로 바꿉니다.\" about g1-t4/1",
                    ],
                ),
                (
                    46,
                    &[
                        "Files Done Edit /fixture/1/work/b.txt \"@@ -1,2 +1,1 @@\\n-one\\n-two\\n+new\\n\"",
                    ],
                ),
                (
                    54,
                    &[
                        "g1-r5 Files [AllowOnce, RefuseAndStop] Edit /fixture/1/work/b.txt \"@@\\n+more\\n\" reason \"파일 끝에 덧붙입니다.\" about g1-t5/1",
                    ],
                ),
                (
                    56,
                    &[
                        "Files Done Edit /fixture/1/work/b.txt \"@@ -1,1 +1,2 @@\\n new\\n+more\\n\"",
                    ],
                ),
                (
                    67,
                    &["Files Failed Add /fixture/1/work/b.txt \"@@ -0,0 +1,1 @@\\n+x\\n\""],
                ),
            ],
        ),
        (
            &ANTIGRAVITY,
            "11-background-wait",
            None,
            vec![
                (14, &["Accepted", "Command \"sleep 8; touch bg1\""]),
                (
                    16,
                    &[
                        "g1-r1 Command [AllowOnce, RefuseAndStop] \"sleep 8; touch bg1\" about g1-t2/1",
                    ],
                ),
                (17, &["closed g1-r1"]),
                (19, &[]),
                (21, &["Command Done \"sleep 8; touch bg1\" \"\" Some(0)"]),
                (22, &[]),
                (24, &["tokens 4016 80 0 0", "end Completed"]),
            ],
        ),
        (
            &ANTIGRAVITY,
            "10-mcp-pps",
            Some(5),
            vec![
                (31, &["Accepted", "Tool Running whoami alpha \"\""]),
                (
                    32,
                    &["g1-r1 Tool [AllowOnce, RefuseAndStop] \"alpha · whoami\" about g1-t2/1"],
                ),
                (33, &["closed g1-r1"]),
                (35, &["Tool Done whoami alpha \"i am alpha-A\""]),
                (60, &["UnknownRequest session/request_permission turn None"]),
                (
                    71,
                    &["g1-r2 Tool [AllowOnce, RefuseAndStop] \"alpha · whoami\" about g1-t3/1"],
                ),
                (77, &["tokens 5025 100 0 0", "end Completed"]),
            ],
        ),
    ]
}

fn played(traced: &Traced, name: &str, opening: Option<usize>) -> Replay {
    match opening {
        Some(line) => replay_from(traced, name, line),
        None => replay(traced, name),
    }
}

#[test]
fn every_recorded_approval_gives_its_events() {
    for (traced, name, opening, rows) in rows() {
        let replayed = played(traced, name, opening);
        for (line, expected) in rows {
            let events = replayed.events.get(&line).into_iter().flatten();
            let said: Vec<String> = events.filter_map(told).collect();
            assert_eq!(said, expected, "{name}:{line}");
        }
    }
}

#[test]
fn every_recorded_answer_is_written_as_the_trace_has_it() {
    for (traced, name, opening, rows) in rows() {
        let lines = traced.lines(name);
        let replayed = played(traced, name, opening);
        let last = rows.iter().map(|(line, _)| *line).max().unwrap_or(0);
        for (at, line) in lines.iter().enumerate().take(last) {
            let msg = &line["msg"];
            let events = replayed.events.get(&(at + 1)).into_iter().flatten();
            let carded = events.into_iter().any(|event| {
                matches!(event, Event::Item(item)
                    if matches!(item.body, ChatItemBody::Request(_)))
            });
            if line["dir"] == "in" && carded {
                let replies = replayed.writes.iter();
                let replies = replies
                    .filter(|sent| sent["method"].is_null() && sent["id"] == msg["id"])
                    .count();
                assert_eq!(replies, 1, "{name}:{}", at + 1);
            }
            // A reply that picks none of the options is a probe of the tool, not an answer.
            let option = &msg["result"]["outcome"]["optionId"];
            let offered = lines.iter().any(|asked| {
                let options = asked["msg"]["params"]["options"].as_array();
                asked["msg"]["id"] == msg["id"]
                    && options
                        .is_some_and(|all| all.iter().any(|known| known["optionId"] == *option))
            });
            if line["dir"] != "out" || !offered {
                continue;
            }
            // Nothing is written for a card that the refusal of another has closed.
            let ours = replayed.sent.get(&(at + 1)).into_iter().flatten();
            for reply in ours.filter(|reply| reply["id"] == msg["id"]) {
                assert_eq!(reply["result"], msg["result"], "{name}:{}", at + 1);
            }
        }
    }
    // What the tool drops with a refusal is cancelled: no client of the traces did that.
    let cancelled = serde_json::json!({"outcome": {"outcome": "cancelled"}});
    for (traced, name, line, id) in [
        (&OPENCODE, "05-permissions", 56, serde_json::json!(6)),
        (
            &ANTIGRAVITY,
            "05-permissions",
            60,
            serde_json::json!("jetski-acp-front:8"),
        ),
    ] {
        let replayed = replay(traced, name);
        let found = replayed.sent[&line]
            .iter()
            .any(|sent| sent["id"] == id && sent["result"] == cancelled);
        assert!(found, "{name}:{line}");
    }
}
