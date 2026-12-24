//! The text of items: written out, in pieces, and what is kept of it.

use super::*;

#[test]
fn what_a_tool_did_is_not_shown_as_something_else() {
    let mut drive = working();
    let step = drive.line(&uses("a", "Bash", json!({"command": "echo a\rls"})));
    assert_eq!(body(&step.events[0]), &running("echo a\\u{d}ls"));

    let odd = "x\u{202e}\u{1b}[2J";
    let written = "x\\u{202e}\\u{1b}[2J";
    let step = drive.line(&uses(
        "b",
        "Write",
        json!({"file_path": odd, "content": odd}),
    ));
    let diff = format!("@@ -0,0 +1,1 @@\n+{written}\n\\ No newline at end of text\n");
    let wanted = files(written, ChatFileChange::Write, &diff, ItemStatus::Running);
    assert_eq!(body(&step.events[0]), &wanted);

    let name = format!("mcp__{odd}__{odd}");
    let step = drive.line(&uses("c", &name, json!({"q": "\u{202e}"})));
    let ChatItemBody::Tool {
        name,
        server,
        input,
        ..
    } = body(&step.events[0])
    else {
        panic!("not a tool");
    };
    assert_eq!((name.as_str(), server.as_deref()), (written, Some(written)));
    assert_eq!(input, "{\"q\":\"\\u{202e}\"}");

    let step = drive.line(&came("a", "a\rb\u{1b}[31mred", false, json!({})));
    let ChatItemBody::Command { output, .. } = body(&step.events[0]) else {
        panic!("not a command");
    };
    assert_eq!(output.text, "bred");
}

#[test]
fn the_same_ids_in_two_turns_are_two_items() {
    let mut drive = Drive::opened(open_of("/w"));
    let keys = |drive: &mut Drive| -> Vec<String> {
        drive.events.clear();
        drive.line(
            &json!({"type": "system", "subtype": "status", "status": "requesting",
            "session_id": ID}),
        );
        drive.line(&start("msg_1"));
        drive.line(&piece(0, "a"));
        drive.line(&text("msg_1", "a"));
        drive.line(&uses("toolu_1", "Bash", json!({"command": "ls"})));
        drive.line(&start("msg_1"));
        drive.line(&piece(0, "a"));
        drive.line(&text("msg_1", "a"));
        drive.line(&json!({"type": "result", "session_id": ID}));
        let open = drive.events.iter().filter_map(|event| match event {
            Event::Item(update) if update.open => Some(update.key.clone()),
            _ => None,
        });
        open.collect()
    };
    assert_eq!(
        keys(&mut drive),
        ["g1-t1/1:0", "g1-t1/toolu_1", "g1-t1/2:0"]
    );
    assert_eq!(
        keys(&mut drive),
        ["g1-t2/1:0", "g1-t2/toolu_1", "g1-t2/2:0"]
    );
}

/// The text of each item: what its open item and pieces add up to, and what closed it.
fn flowed<'a>(events: impl Iterator<Item = &'a Event>) -> Vec<(String, String)> {
    let mut open: Vec<(String, String)> = Vec::new();
    let mut whole = Vec::new();
    for event in events {
        match event {
            Event::Item(update) => {
                let (ChatItemBody::Answer { text, .. } | ChatItemBody::Thinking { text }) =
                    &update.body
                else {
                    continue;
                };
                let at = open.iter().position(|(key, _)| *key == update.key);
                if update.open {
                    if let Some(at) = at {
                        open.remove(at);
                    }
                    open.push((update.key.clone(), text.clone()));
                } else if let Some(at) = at {
                    whole.push((open.remove(at).1, text.clone()));
                }
            }
            Event::Append { key, text } => {
                if let Some((_, so_far)) = open.iter_mut().find(|(open, _)| open == key) {
                    so_far.push_str(text);
                }
            }
            _ => {}
        }
    }
    whole
}

#[test]
fn the_pieces_make_the_whole() {
    let mut pieced = 0;
    for entry in std::fs::read_dir(traces_folder()).expect("the traces") {
        let name = entry
            .expect("an entry")
            .file_name()
            .into_string()
            .expect("a name");
        let Some(name) = name.strip_suffix(".jsonl") else {
            continue;
        };
        let replay = played(name);
        for (so_far, closed) in flowed(replay.all()) {
            assert_eq!(so_far, closed, "{name}");
            pieced += 1;
        }
    }
    assert!(pieced > 50, "{pieced}");

    let mut drive = working();
    drive.events.clear();
    drive.line(&start("msg_1"));
    let pieces = ["a\u{1b}", "[31mb\r", "c\nd", "\r"];
    for part in pieces {
        drive.line(&piece(0, part));
    }
    drive.line(&text("msg_1", &pieces.concat()));
    // A line an earlier piece gave out is not taken back: writing over it starts a new one.
    assert_eq!(
        flowed(drive.events.iter()),
        [("ab\nc\nd".to_owned(), "c\nd".to_owned())]
    );
}

#[test]
fn an_answer_cut_off_is_told_once() {
    let replay = played("out_cut");
    let mut keys: Vec<&str> = (replay.all())
        .filter_map(|event| match event {
            Event::Item(update) if matches!(update.body, ChatItemBody::Answer { .. }) => {
                Some(update.key.as_str())
            }
            _ => None,
        })
        .collect();
    keys.dedup();
    assert_eq!(keys, ["g1-t1/1:0"]);

    let mut drive = working();
    drive.line(&start("msg_1"));
    drive.line(&piece(0, "part"));
    let mut cut = stream(json!({"type": "message_stop"}));
    cut["abandoned_blocks"] = json!({"api_message_id": "msg_1", "from_block_index": 0});
    assert_eq!(drive.line(&cut).events, []);
    drive.line(&start("msg_2"));
    let step = drive.line(&uses("a", "Bash", json!({"command": "ls"})));
    assert_eq!(step.events.len(), 1);
    let step = drive.line(&json!({"type": "result", "session_id": ID}));
    assert_eq!(
        step.events[..2],
        [
            closed("g1-t1/1:0", ItemStatus::Stopped),
            closed("g1-t1/a", ItemStatus::Stopped),
        ]
    );
}

#[test]
fn what_flows_is_not_kept() {
    let trace = trace("e4_thinking");
    let mut drive = Drive::opened(open_of("/w"));
    for at in [8, 9, 10, 12, 14] {
        drive.line(&trace[at - 1]["msg"]);
    }
    let saved = drive.adapter.save().state;
    assert!(!saved.contains("let me thi"), "{saved}");
}

#[test]
fn half_an_emoji_does_not_empty_a_field() {
    let mut drive = working();
    let line = |block: &str| {
        format!(
            r#"{{"type":"assistant","session_id":"{ID}","message":{{"id":"m","content":[{block}]}}}}"#
        )
    };
    let call =
        r#"{"type":"tool_use","id":"a","name":"Bash","input":{"command":"echo \ud83d \\ud83d"}}"#;
    let step = drive.input(crate::adapter::claude::replay::out(line(call).as_bytes()));
    assert_eq!(body(&step.events[0]), &running("echo \u{fffd} \\ud83d"));
    let answered = r#"{"type":"text","text":"a\udc00b\ud83d\ude00"}"#;
    let step = drive.input(crate::adapter::claude::replay::out(
        line(answered).as_bytes(),
    ));
    assert_eq!(body(&step.events[0]), &answer("a\u{fffd}b\u{1f600}"));
}
