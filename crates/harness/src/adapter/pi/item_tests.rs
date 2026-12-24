//! Tool calls and what is kept of them.

use super::open_tests::Drive;
use super::turn_tests::{begun, chat, fed, recorded};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

fn start(id: &str, name: &str, args: Value) -> Value {
    json!({"type": "tool_execution_start", "toolCallId": id, "toolName": name, "args": args})
}

fn update(id: &str, text: &str) -> Value {
    json!({"type": "tool_execution_update", "toolCallId": id,
        "partialResult": {"content": [{"type": "text", "text": text}]}})
}

fn end(id: &str, result: Value, failed: bool) -> Value {
    json!({"type": "tool_execution_end", "toolCallId": id, "result": result, "isError": failed})
}

fn text(text: &str) -> Value {
    json!({"content": [{"type": "text", "text": text}]})
}

/// An open conversation with a turn that runs, which every tool call is in.
fn running() -> Drive {
    let mut drive = chat();
    begun(&mut drive, "i0", "go");
    fed(
        &mut drive,
        json!({"type": "message_start", "message": {"role": "user", "content": "go"}}),
    );
    drive
}

/// The one item of a step.
fn item(step: &Step) -> &ItemUpdate {
    match &step.events[..] {
        [Event::Item(update)] => update,
        other => panic!("{other:?}"),
    }
}

fn output(body: &ChatItemBody) -> &ChatOutput {
    match body {
        ChatItemBody::Command { output, .. } | ChatItemBody::Tool { output, .. } => output,
        other => panic!("{other:?}"),
    }
}

#[test]
fn what_a_tool_did_is_not_shown_as_something_else() {
    let mut drive = running();
    let step = fed(
        &mut drive,
        start("c1", "bash", json!({"command": "echo a\rls"})),
    );
    let ChatItemBody::Command {
        command, folder, ..
    } = &item(&step).body
    else {
        panic!("{step:?}");
    };
    assert_eq!(command, "echo a\\u{d}ls");
    assert_eq!(folder.as_deref(), Some("/w"));
    let step = fed(&mut drive, end("c1", text("1\r2"), false));
    assert_eq!(output(&item(&step).body).text, "2");

    let args = json!({"path": "\u{202e}gpj", "content": "x"});
    let step = fed(&mut drive, start("c2", "write", args));
    let ChatItemBody::Files { files, .. } = &item(&step).body else {
        panic!("{step:?}");
    };
    assert_eq!(files[0].path, "/w/\\u{202e}gpj");

    let step = fed(
        &mut drive,
        start("c3", "re\u{1b}ad", json!({"path": "\u{202e}x"})),
    );
    let ChatItemBody::Tool { name, input, .. } = &item(&step).body else {
        panic!("{step:?}");
    };
    assert_eq!(name, "re\\u{1b}ad");
    assert_eq!(input, "{\"path\":\"\\u{202e}x\"}");

    // A path that names its place by itself is not put under the folder.
    for path in ["~/a", "skill://first", "/etc/hosts"] {
        let step = fed(&mut drive, start("c4", "edit", json!({"path": path})));
        let body = step.events.last().expect("an item");
        let Event::Item(ItemUpdate {
            body: ChatItemBody::Files { files, .. },
            ..
        }) = body
        else {
            panic!("{step:?}");
        };
        assert_eq!(files[0].path, path);
    }
}

#[test]
fn every_character_written_into_a_file_is_shown() {
    let files = |step: &Step| match &step.events.last().expect("an item") {
        Event::Item(ItemUpdate {
            body: ChatItemBody::Files { files, .. },
            ..
        }) => files[0].diff.clone(),
        other => panic!("{other:?}"),
    };
    let mut drive = running();
    let args = json!({"path": "a.sh", "content": "rm x\rsafe\n"});
    let step = fed(&mut drive, start("c1", "write", args));
    assert_eq!(files(&step), "@@ -0,0 +1,1 @@\n+rm x\\u{d}safe\n");

    fed(&mut drive, start("c2", "edit", json!({"path": "a.sh"})));
    let result = json!({"content": [], "details": {"patch": "@@ -1 +1 @@\n-a\n+rm x\rsafe\n"}});
    let step = fed(&mut drive, end("c2", result, false));
    assert_eq!(files(&step), "@@ -1 +1 @@\n-a\n+rm x\\u{d}safe\n");
}

#[test]
fn an_output_that_moved_on_is_replaced() {
    let mut drive = running();
    let opened = fed(&mut drive, start("c1", "bash", json!({"command": "yes"})));
    let key = item(&opened).key.clone();
    let step = fed(&mut drive, update("c1", "a\nb\n"));
    assert_eq!(
        step.events,
        [Event::Append {
            key: key.clone(),
            text: "a\nb\n".into()
        }]
    );
    let step = fed(&mut drive, update("c1", "x\ny\n"));
    let replaced = item(&step);
    assert!(replaced.open);
    assert_eq!(replaced.key, key);
    assert_eq!(output(&replaced.body).text, "x\ny\n");
}

#[test]
fn a_failed_edit_says_why() {
    let mut drive = running();
    let started = recorded("turn", 51);
    let input = started["args"].to_string();
    let id = started["toolCallId"].as_str().expect("an id").to_owned();
    fed(&mut drive, started);
    let step = fed(&mut drive, end(&id, text("Could not find it"), true));
    let closed = item(&step);
    assert!(!closed.open);
    assert_eq!(
        closed.body,
        ChatItemBody::Tool {
            name: "edit".into(),
            server: None,
            input,
            output: ChatOutput {
                text: "Could not find it".into(),
                left_out: 0
            },
            status: ItemStatus::Failed,
        }
    );
}

/// An extension's own tool may be named `edit` and say no patch.
#[test]
fn an_edit_without_a_patch_is_shown_as_a_tool() {
    let mut drive = running();
    let args = json!({"path": "a.txt", "old": "x"});
    let input = args.to_string();
    fed(&mut drive, start("c1", "edit", args));
    let step = fed(&mut drive, end("c1", text("done"), false));
    assert_eq!(
        item(&step).body,
        ChatItemBody::Tool {
            name: "edit".into(),
            server: None,
            input,
            output: ChatOutput {
                text: "done".into(),
                left_out: 0
            },
            status: ItemStatus::Done,
        }
    );
}

#[test]
fn a_shortened_answer_is_shown_when_nothing_else_was() {
    let mut drive = chat();
    begun(&mut drive, "i1", "go");
    let content = "abc\n…[12 chars elided for RPC frame]";
    let line = json!({"type": "message_update",
        "assistantMessageEvent": {"type": "text_end", "contentIndex": 0, "content": content}});
    let step = fed(&mut drive, line);
    let shown = ChatItemBody::Answer {
        text: content.into(),
        questions: Vec::new(),
    };
    assert!(
        step.events
            .iter()
            .any(|event| matches!(event, Event::Item(update) if update.body == shown)),
        "{step:?}"
    );
}

#[test]
fn arguments_of_another_shape_are_shown_as_they_are() {
    let mut drive = running();
    for (name, args) in [
        ("bash", json!({"command": ["ls"]})),
        ("write", json!({"path": "a"})),
        ("edit", json!(["a"])),
    ] {
        let input = args.to_string();
        let step = fed(&mut drive, start(name, name, args));
        let ChatItemBody::Tool {
            name: shown,
            input: said,
            ..
        } = &item(&step).body
        else {
            panic!("{step:?}");
        };
        assert_eq!((shown.as_str(), said), (name, &input));
    }
}

#[test]
fn a_call_that_lost_its_end_is_closed_by_its_message() {
    let mut drive = running();
    let opened = fed(&mut drive, start("c1", "bash", json!({"command": "ls"})));
    let message = json!({"type": "message_end", "message": {"role": "toolResult",
        "toolCallId": "c1", "content": [{"type": "text", "text": "a.txt"}], "isError": false}});
    let step = fed(&mut drive, message.clone());
    let closed = item(&step);
    assert!(!closed.open);
    assert_eq!(closed.key, item(&opened).key);
    assert_eq!(output(&closed.body).text, "a.txt");
    // And nothing when the call has ended.
    assert_eq!(fed(&mut drive, message), Step::default());
}

#[test]
fn a_call_id_that_comes_again_is_a_new_item() {
    let mut drive = running();
    let line = start("c1", "bash", json!({"command": "ls"}));
    let first = item(&fed(&mut drive, line.clone())).key.clone();
    let step = fed(&mut drive, line);
    let [
        Event::Closed {
            key,
            status: ItemStatus::Stopped,
        },
        Event::Item(second),
    ] = &step.events[..]
    else {
        panic!("{:?}", step.events);
    };
    assert_eq!(*key, first);
    assert_ne!(second.key, first);
    assert!(second.open);
}

#[test]
fn a_cut_output_counts_what_is_missing() {
    let mut drive = running();
    fed(&mut drive, start("c1", "bash", json!({"command": "yes"})));
    let kept = "a".repeat(1000);
    let result = json!({
        "content": [{"type": "text", "text": "cut"}],
        "structuredContent": {"output": kept, "truncated": true, "exit_code": 0},
        "details": {"truncation": {"totalBytes": 3_000_000}},
    });
    let step = fed(&mut drive, end("c1", result, false));
    let shown = output(&item(&step).body);
    assert_eq!((shown.text.len(), shown.left_out), (1000, 2_999_000));
}

#[test]
fn the_state_holds_nothing_that_was_said() {
    let mut drive = running();
    let said = recorded("retry_followup", 4)["message"]
        .as_str()
        .expect("a text")
        .to_owned();
    begun(&mut drive, "i1", &said);
    for line in 6..=30 {
        fed(&mut drive, recorded("retry_followup", line));
    }
    // A command that runs beside the answer that streams.
    fed(&mut drive, start("c1", "bash", json!({"command": "ls"})));
    fed(&mut drive, update("c1", "printed by the command"));
    let state = drive.adapter.save().state;
    for said in ["first @@", "chunk0", "printed by the command"] {
        assert!(!state.contains(said), "{said}");
    }
    assert!(state.contains("\"texts\""));
}

#[test]
fn a_path_pi_does_not_take_as_written_claims_no_file() {
    // Pi drops an `@` in front and resolves `file://`, so these can leave the folder. To it
    // `:` and `[` are parts of a name.
    let cases = [
        ("@/abs/at.txt", false),
        ("@notes.md", false),
        ("file:///etc/hosts", false),
        ("a:b", true),
        ("[x]", true),
    ];
    for tool in ["write", "edit"] {
        for (path, file) in cases {
            let mut drive = running();
            let args = json!({"path": path, "content": "x"});
            // An edit that says no patch is shown as a tool.
            let details = json!({"patch": "@@ -1 +1 @@\n-a\n+b\n"});
            let result = json!({"content": [text("done")], "details": details});
            for line in [start("c", tool, args), end("c", result, false)] {
                let step = fed(&mut drive, line);
                let body = &item(&step).body;
                let shown = matches!(body, ChatItemBody::Files { .. });
                assert_eq!(shown, file, "{tool} {path}: {body:?}");
            }
        }
    }
}
