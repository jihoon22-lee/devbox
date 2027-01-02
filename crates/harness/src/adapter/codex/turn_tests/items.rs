//! Items, text in pieces, warnings and what cannot be read.

use super::{accepted, append, instruct, item, notice, played, running, started, update};
use crate::adapter::codex::Codex;
use crate::adapter::codex::open_tests::{Drive, hi, open_of};
use crate::adapter::codex::replay::{Play, replay};
use crate::adapter::{Command, Event, Input, Tool};
use crate::model::*;
use serde_json::{Value, json};

#[test]
fn every_kind_of_item_becomes_a_common_one() {
    let tool =
        |name: &str, server: Option<&str>, input: &str, output: &str, status| ChatItemBody::Tool {
            name: name.into(),
            server: server.map(Into::into),
            input: input.into(),
            output: ChatOutput {
                text: output.into(),
                left_out: 0,
            },
            status,
        };
    let file = |path: &str, change, diff: &str| ChatFile {
        path: path.into(),
        change,
        diff: diff.into(),
        left_out: 0,
    };
    let change =
        |path: &str, kind: Value, diff: &str| json!({"path": path, "kind": kind, "diff": diff});
    let hidden = |name: &str| ChatItemBody::Hidden { name: name.into() };
    let table = [
        (
            json!({"type": "userMessage", "clientId": null, "content": [
                {"type": "text", "text": "a"}, {"type": "skill", "name": "s", "path": "/s"},
                {"type": "text", "text": "b"}]}),
            ChatItemBody::User {
                text: "a\nb".into(),
                instruction: None,
                images: vec![],
            },
        ),
        (
            json!({"type": "agentMessage", "text": "t", "questions": [{"title": "Why?\u{202e}"}]}),
            ChatItemBody::Answer {
                text: "t".into(),
                questions: vec![ChatField {
                    name: "q1".into(),
                    label: "Why?\\u{202e}".into(),
                    kind: FieldKind::Text,
                    ..ChatField::default()
                }],
            },
        ),
        (
            json!({"type": "reasoning", "summary": ["a", "b"], "content": ["RAW"]}),
            ChatItemBody::Thinking {
                text: "a\n\nb".into(),
            },
        ),
        (
            json!({"type": "commandExecution", "command": "ls", "cwd": "/w", "status": "declined",
                "aggregatedOutput": null, "exitCode": null}),
            ChatItemBody::Command {
                command: "ls".into(),
                folder: Some("/w".into()),
                output: ChatOutput::default(),
                exit_code: None,
                status: ItemStatus::Refused,
            },
        ),
        (
            json!({"type": "fileChange", "status": "failed", "changes": [
                change("/a", json!({"type": "add"}), "x\ny\n"),
                change("/b", json!({"type": "delete"}), "z"),
                change("/c", json!({"type": "update", "move_path": "/d"}), "@@\n"),
                change("/e", json!({"type": "add"}), ""),
            ]}),
            ChatItemBody::Files {
                files: vec![
                    file("/a", ChatFileChange::Add, "@@ -0,0 +1,2 @@\n+x\n+y\n"),
                    file(
                        "/b",
                        ChatFileChange::Delete,
                        "@@ -1,1 +0,0 @@\n-z\n\\ No newline at end of text\n",
                    ),
                    file("/c", ChatFileChange::Move { to: "/d".into() }, "@@\n"),
                    file("/e", ChatFileChange::Add, ""),
                ],
                more: 0,
                status: ItemStatus::Failed,
            },
        ),
        (
            json!({"type": "mcpToolCall", "server": "s", "tool": "ask", "status": "completed",
                "arguments": {"q": 1}, "result": {"content": [{"type": "text", "text": "yes"}]}}),
            tool("ask", Some("s"), r#"{"q":1}"#, "yes", ItemStatus::Done),
        ),
        (
            json!({"type": "mcpToolCall", "server": "s", "tool": "ask", "status": "failed",
                "arguments": {}, "error": {"message": "user rejected MCP tool call"}}),
            tool(
                "ask",
                Some("s"),
                "{}",
                "user rejected MCP tool call",
                ItemStatus::Failed,
            ),
        ),
        (
            json!({"type": "dynamicToolCall", "tool": "probe", "status": "completed",
                "arguments": {"q": "x"}, "contentItems": [{"type": "inputText", "text": "r"}]}),
            tool("probe", None, r#"{"q":"x"}"#, "r", ItemStatus::Done),
        ),
        (
            json!({"type": "collabAgentToolCall", "tool": "spawnAgent", "status": "completed",
                "prompt": "go"}),
            tool("spawnAgent", None, "go", "", ItemStatus::Done),
        ),
        (
            json!({"type": "webSearch", "query": "rust"}),
            tool("webSearch", None, "rust", "", ItemStatus::Done),
        ),
        (
            json!({"type": "imageGeneration", "status": "completed", "revisedPrompt": "a cat",
                "result": "aGVsbG8="}),
            tool("imageGeneration", None, "a cat", "", ItemStatus::Done),
        ),
        (
            json!({"type": "plan", "text": "1. do"}),
            ChatItemBody::Plan {
                text: "1. do".into(),
                steps: None,
            },
        ),
        (
            json!({"type": "contextCompaction"}),
            ChatItemBody::Compaction {
                status: ItemStatus::Done,
            },
        ),
        (json!({"type": "hookPrompt"}), hidden("hookPrompt")),
        (json!({"type": "sleep"}), hidden("sleep")),
        (json!({"type": "somethingNew"}), hidden("somethingNew")),
    ];
    let mut drive = running();
    for (n, (mut said, body)) in table.into_iter().enumerate() {
        said["id"] = json!(format!("i{n}"));
        let step = drive.line(&item("item/completed", said.clone()));
        assert_eq!(update(&step.events[0]).body, body, "{said}");
        assert_eq!(update(&step.events[0]).key, format!("u-1/i{n}"));
    }
}

#[test]
fn text_in_pieces_is_cleaned_across_a_reload() {
    let mut drive = running();
    let command = json!({"type": "commandExecution", "id": "c", "command": "x",
        "status": "inProgress"});
    drive.line(&item("item/started", command));
    let delta = |method: &str, id: &str, text: &str| {
        notice(
            method,
            json!({"turnId": "u-1", "itemId": id, "delta": text}),
        )
    };
    let output = |text: &str| delta("item/commandExecution/outputDelta", "c", text);
    assert_eq!(
        drive.line(&output("a\u{1b}[3")).events,
        [append("u-1/c", "a")]
    );
    drive.adapter = Codex.load(&drive.adapter.save()).expect("loads");
    assert_eq!(drive.line(&output("1mb")).events, [append("u-1/c", "b")]);
    assert!(drive.line(&output("\u{1b}[0m")).events.is_empty());
    assert!(
        drive
            .line(&delta("item/plan/delta", "nope", "x"))
            .events
            .is_empty()
    );
    let raw = delta("item/reasoning/textDelta", "c", "RAW");
    assert!(drive.line(&raw).events.is_empty());

    // Parts of a reasoning summary are kept apart.
    drive.line(&item(
        "item/started",
        json!({"type": "reasoning", "id": "r", "summary": []}),
    ));
    let summary = |text: &str, part: u32| {
        let mut line = delta("item/reasoning/summaryTextDelta", "r", text);
        line["params"]["summaryIndex"] = json!(part);
        line
    };
    assert_eq!(drive.line(&summary("a", 0)).events, [append("u-1/r", "a")]);
    assert_eq!(drive.line(&summary("b", 0)).events, [append("u-1/r", "b")]);
    assert_eq!(
        drive.line(&summary("c", 1)).events,
        [append("u-1/r", "\n\nc")]
    );
}

#[test]
fn a_plan_of_a_turn_is_one_item() {
    let mut drive = running();
    let step = drive.line(&notice(
        "turn/plan/updated",
        json!({"turnId": "u-1", "explanation": null, "plan": [
            {"step": "a", "status": "completed"},
            {"step": "b", "status": "inProgress"},
            {"step": "c", "status": "pending"},
        ]}),
    ));
    let plan = update(&step.events[0]);
    assert_eq!(plan.key, "u-1/plan");
    let text = "[x] a\n[~] b\n[ ] c".into();
    assert_eq!(
        plan.body,
        ChatItemBody::Plan {
            text,
            steps: Some(vec![
                ChatPlanStep {
                    text: "a".into(),
                    status: ChatPlanProgress::Completed
                },
                ChatPlanStep {
                    text: "b".into(),
                    status: ChatPlanProgress::InProgress
                },
                ChatPlanStep {
                    text: "c".into(),
                    status: ChatPlanProgress::Pending
                },
            ]),
        }
    );
}

#[test]
fn plan_progress_can_be_explicitly_cleared() {
    let mut drive = running();
    let step = drive.line(&notice(
        "turn/plan/updated",
        json!({"turnId":"u-1","plan":[]}),
    ));
    let item = update(&step.events[0]);
    assert_eq!(
        serde_json::to_value(&item.body).expect("serialize"),
        json!({"kind":"plan","text":"","steps":[]})
    );
}

#[test]
fn plan_progress_uses_only_the_structured_update() {
    let mut drive = running();
    let plan = |status: &str| {
        notice(
            "turn/plan/updated",
            json!({"turnId":"u-1", "plan":[{"step":"one","status":status}]}),
        )
    };
    let step = drive.line(&plan("inProgress"));
    let item = update(&step.events[0]);
    assert_eq!(
        serde_json::to_value(&item.body).expect("serialize"),
        json!({"kind":"plan","text":"[~] one","steps":[{"text":"one","status":"inProgress"}]})
    );
    let step = drive.line(&plan("future"));
    let item = update(&step.events[0]);
    assert_eq!(
        serde_json::to_value(&item.body).expect("serialize"),
        json!({"kind":"plan","text":"[ ] one"})
    );
}

#[test]
fn a_warning_is_shown_once_and_the_one_about_trust_never() {
    let mut drive = Drive::opened(open_of("/w"));
    let warned = |drive: &mut Drive, method: &str, params: Value| {
        let step = drive.line(&json!({"method": method, "params": params}));
        step.events
            .iter()
            .map(|e| update(e).body.clone())
            .collect::<Vec<_>>()
    };
    let body = |text: &str| ChatItemBody::Notice {
        level: NoticeLevel::Info,
        code: NoticeCode::Tool,
        text: text.into(),
    };
    let params = json!({"summary": "Old \u{1b}[1mthing", "details": "Use the new one."});
    assert_eq!(
        warned(&mut drive, "deprecationNotice", params.clone()),
        [body("Old thing\nUse the new one.")]
    );
    assert!(warned(&mut drive, "deprecationNotice", params).is_empty());
    let message = json!({"message": "careful"});
    assert_eq!(warned(&mut drive, "warning", message), [body("careful")]);
    let trust = json!({"summary": "Project-local config, hooks, and exec policies are disabled in \
        the following folders"});
    assert!(warned(&mut drive, "configWarning", trust).is_empty());
    let other = json!({"message": "not ours", "threadId": "t-2"});
    assert!(warned(&mut drive, "warning", other).is_empty());
}

#[test]
fn what_cannot_be_read_changes_nothing_else() {
    for (name, thread) in [
        (
            "01-startup-simple-turn",
            "01a2a2a9-9637-77b0-a452-d202070a6b01",
        ),
        (
            "03-plan-and-reasoning",
            "01a2a2b2-6cd3-7591-9389-333263dd1606",
        ),
    ] {
        let line = |method: &str, params: Value| {
            json!({"method": method, "params": params})
                .to_string()
                .into_bytes()
        };
        let unknown = json!({"threadId": thread, "turnId": "noise",
            "item": {"type": "brandNew", "id": "n"}});
        let noise = [
            line("item/started", unknown),
            line("brand/new", json!({"threadId": thread})),
            br#"{"method":"turn/completed","params":{"thre"#.to_vec(),
            br#"[1,"turn/completed",{},{}]"#.to_vec(),
        ];
        let clean = played(name);
        let mut noisy = replay(
            name,
            &Play {
                noise: &noise,
                ..Play::default()
            },
        );
        for events in noisy.events.values_mut() {
            events.retain(|event| {
                !matches!(event, Event::Item(update)
                    if matches!(&update.body, ChatItemBody::Hidden { name } if name == "brandNew"))
            });
        }
        noisy.events.retain(|_, events| !events.is_empty());
        assert_eq!(noisy.events, clean.events, "{name}");
    }
}

fn said(id: &str) -> Value {
    json!({"type": "userMessage", "id": format!("m-{id}"), "clientId": id, "content": []})
}

#[test]
fn a_message_of_ours_is_accepted_once_and_an_unknown_one_says_nothing() {
    let mut drive = running();
    assert_eq!(
        drive.line(&item("item/started", said("i-1"))).events,
        [accepted("i-1")]
    );
    for method in ["item/started", "item/completed"] {
        assert!(drive.line(&item(method, said("i-1"))).events.is_empty());
        let unknown = drive.line(&item(method, said("stranger")));
        assert!(unknown.events.is_empty(), "{:?}", unknown.events);
    }
}

#[test]
fn a_settled_instruction_is_not_kept() {
    let mut drive = Drive::opened(open_of("/w"));
    for n in 0..50 {
        let (turn, id) = (format!("u-{n}"), format!("settled-{n}"));
        drive.command(instruct(&id, ChosenSettings::default()));
        drive.reply("turn/start", json!({"turn": {"id": turn}}));
        drive.line(&started(&turn));
        let echo = notice("item/started", json!({"turnId": turn, "item": said(&id)}));
        assert_eq!(drive.line(&echo).events, [accepted(&id)]);
        drive.line(&notice("turn/completed", json!({"turn": {"id": turn}})));
    }
    drive.command(instruct("settled-refused", ChosenSettings::default()));
    drive.error("turn/start", "no");
    drive.command(Command::Steer {
        id: "settled-steer".into(),
        turn: "u-49".into(),
        content: hi(),
    });
    drive.error("turn/steer", "no");
    let lost = drive.unconfirmed(Input::Do(instruct(
        "settled-lost",
        ChosenSettings::default(),
    )));
    drive.unconfirmed(Input::NotWritten(lost.writes[0].id));

    let saved = drive.adapter.save().state;
    assert!(!saved.contains("settled-"), "{saved}");
    for id in ["settled-refused", "settled-steer", "settled-lost"] {
        let late = drive.line(&item("item/started", said(id)));
        assert!(late.events.is_empty(), "{id}");
    }
}

/// What says what a tool did is shown with every character it has.
#[test]
fn what_a_tool_did_is_not_shown_as_something_else() {
    let mut drive = running();
    let mut body = |mut said: Value| {
        said["id"] = json!("x");
        let step = drive.line(&item("item/completed", said));
        update(&step.events[0]).body.clone()
    };
    let command = body(json!({"type": "commandExecution", "command": "echo a\rls",
        "cwd": "/w/\u{202e}gpj", "aggregatedOutput": "1\r2", "status": "completed"}));
    let ChatItemBody::Command {
        command,
        folder,
        output,
        ..
    } = command
    else {
        panic!("a command");
    };
    assert_eq!(command, "echo a\\u{d}ls");
    assert_eq!(folder.as_deref(), Some("/w/\\u{202e}gpj"));
    assert_eq!(output.text, "2");

    let files = body(
        json!({"type": "fileChange", "status": "completed", "changes": [
            {"path": "evil.sh\rREADME.md", "diff": "@@\n",
                "kind": {"type": "update", "move_path": "a\u{202e}hs.txt"}},
        ]}),
    );
    let ChatItemBody::Files { files, .. } = files else {
        panic!("files");
    };
    assert_eq!(files[0].path, "evil.sh\\u{d}README.md");
    let to = "a\\u{202e}hs.txt".into();
    assert_eq!(files[0].change, ChatFileChange::Move { to });

    // What was written into a file is all there, also what a terminal would have hidden.
    let files = body(
        json!({"type": "fileChange", "status": "completed", "changes": [
            {"path": "/a", "diff": "rm x\rsafe\n\u{1b}]0;\nlast", "kind": {"type": "add"}},
        ]}),
    );
    let ChatItemBody::Files { files, .. } = files else {
        panic!("files");
    };
    assert_eq!(
        files[0].diff,
        "@@ -0,0 +1,3 @@\n+rm x\\u{d}safe\n+\\u{1b}]0;\n+last\n\\ No newline at end of text\n"
    );

    let tool = body(
        json!({"type": "mcpToolCall", "server": "s\rt", "tool": "a\u{202e}b",
        "status": "completed", "arguments": {"q": "\u{202e}"}}),
    );
    let ChatItemBody::Tool {
        name,
        server,
        input,
        ..
    } = tool
    else {
        panic!("a tool");
    };
    assert_eq!(name, "a\\u{202e}b");
    assert_eq!(server.as_deref(), Some("s\\u{d}t"));
    assert_eq!(input, "{\"q\":\"\\u{202e}\"}");
    let search = body(json!({"type": "webSearch", "query": "\u{1b}[8mhidden"}));
    let ChatItemBody::Tool { input, .. } = search else {
        panic!("a tool");
    };
    assert_eq!(input, "\\u{1b}[8mhidden");
}

#[test]
fn five_hundred_skills_are_listed() {
    let mut drive = Drive::opened(open_of("/w"));
    let skills: Vec<Value> = (0..501)
        .map(|n| {
            json!({"name": format!("s{n}"), "description": "", "path": format!("/s/{n}"),
                "enabled": true})
        })
        .collect();
    let step = drive.reply("skills/list", json!({"data": [{"skills": skills}]}));
    assert!(matches!(&step.events[..], [Event::Commands(commands)] if commands.len() == 500));
}
