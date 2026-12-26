//! The recorded traces, and texts in pieces.

use super::*;

/// The events of one line, without the command list and the context unless the row has them.
fn check(traced: &Traced, name: &str, rows: Vec<(usize, Vec<Event>)>) {
    let replay = replay(traced, name);
    for (line, expected) in rows {
        let wanted = |event: &&Event| match event {
            Event::Context { .. } => expected.iter().any(|e| matches!(e, Event::Context { .. })),
            Event::Commands(_) => false,
            _ => true,
        };
        let events = replay.events.get(&line).into_iter().flatten();
        let events: Vec<Event> = events.filter(wanted).cloned().collect();
        assert_eq!(events, expected, "{name}:{line}");
    }
}

fn commands(traced: &Traced, name: &str, line: usize) -> Vec<String> {
    let replay = replay(traced, name);
    let commands = replay.events[&line].iter().find_map(|event| match event {
        Event::Commands(commands) => Some(commands),
        _ => None,
    });
    let commands = commands.expect("commands").iter();
    commands.map(|command| command.name.clone()).collect()
}

#[test]
fn every_recorded_answer_gives_its_events() {
    let completed = || ended("g1-t1", TurnEnd::Completed);
    assert_eq!(
        commands(&OPENCODE, "01-start", 5),
        ["opencode", "report", "browser"]
    );
    check(
        &OPENCODE,
        "01-start",
        vec![
            (6, vec![started("g1-t1")]),
            (7, vec![]),
            (
                8,
                vec![accepted("line-6"), thought("g1-t1/1", "mock reasoning")],
            ),
            (9, vec![closed("g1-t1/1"), said("g1-t1/2", "hello there")]),
            (10, vec![context(1022, 100_000)]),
            (
                11,
                vec![tokens(1002, 20, 0, 0), closed("g1-t1/2"), completed()],
            ),
        ],
    );

    let listed = commands(&ANTIGRAVITY, "03-first-turn", 5);
    assert_eq!(listed.len(), 11, "{listed:?}");
    assert_eq!((listed[0].as_str(), listed[10].as_str()), ("goal", "usage"));
    check(
        &ANTIGRAVITY,
        "03-first-turn",
        vec![
            (6, vec![context(0, 1_048_576)]),
            (7, vec![started("g1-t1")]),
            (
                8,
                vec![accepted("line-7"), thought("g1-t1/1", "mock reasoning")],
            ),
            (9, vec![closed("g1-t1/1"), said("g1-t1/2", "hello there")]),
            (10, vec![context(1021, 1_048_576)]),
            (
                11,
                vec![tokens(1001, 20, 0, 0), closed("g1-t1/2"), completed()],
            ),
            (12, vec![]),
        ],
    );

    let signed_out = "Authentication required: provider authentication required";
    check(
        &OPENCODE,
        "03-error-401",
        vec![
            (5, vec![started("g1-t1")]),
            (
                8,
                vec![
                    accepted("line-5"),
                    ended("g1-t1", failed(FailReason::SignIn, signed_out)),
                ],
            ),
        ],
    );
    let quota = "Internal error: You exceeded your current quota, please check your plan and \
                 billing details.";
    check(
        &OPENCODE,
        "15-error-quota",
        vec![(
            8,
            vec![
                accepted("line-5"),
                ended("g1-t1", failed(FailReason::UsageLimit, quota)),
            ],
        )],
    );

    let cut = "OpenAI Chat stream ended without finish_reason";
    check(
        &OPENCODE,
        "03-error-cut-once",
        vec![
            (
                8,
                vec![
                    accepted("line-5"),
                    said("g1-t1/1", "recoveredpartial before cut "),
                ],
            ),
            (
                9,
                vec![notice(
                    "g1-t1/retry",
                    true,
                    NoticeLevel::Info,
                    NoticeCode::Retrying,
                    cut,
                )],
            ),
            (10, vec![closed("g1-t1/retry")]),
            (11, vec![closed("g1-t1/1"), said("g1-t1/2", "recovered")]),
            (
                13,
                vec![tokens(1002, 20, 0, 0), closed("g1-t1/2"), completed()],
            ),
        ],
    );

    let compaction = |status| ChatItemBody::Compaction { status };
    let unknown = Event::Context {
        used: None,
        size: None,
    };
    check(
        &OPENCODE,
        "15-error-context",
        vec![
            (
                8,
                vec![
                    accepted("line-5"),
                    item("g1-t1/1", true, compaction(ItemStatus::Running)),
                ],
            ),
            (
                19,
                vec![
                    item("g1-t1/1", false, compaction(ItemStatus::Done)),
                    unknown,
                ],
            ),
            (20, vec![said("g1-t1/2", "hello from mock")]),
            (21, vec![context(1022, 100_000)]),
            (
                22,
                vec![tokens(1002, 20, 0, 0), closed("g1-t1/2"), completed()],
            ),
        ],
    );

    // A failure told as an answer.
    let refused = "⚠ agent executor error: generating and executing: Error 401, Message: mock \
                   401, Status: UNAUTHENTICATED, Details: []";
    check(
        &ANTIGRAVITY,
        "03-error-401",
        vec![
            (12, vec![accepted("line-11")]),
            (
                13,
                vec![ended("g1-t2", failed(FailReason::SignIn, refused))],
            ),
            (15, vec![accepted("line-14"), said("g1-t3/1", "recovered")]),
            (
                17,
                vec![
                    tokens(2005, 40, 0, 0),
                    closed("g1-t3/1"),
                    ended("g1-t3", TurnEnd::Completed),
                ],
            ),
        ],
    );
    // The tool does not say that its answer was cut.
    check(
        &ANTIGRAVITY,
        "03-error-cut",
        vec![
            (
                13,
                vec![accepted("line-12"), said("g1-t2/1", "partial before cut ")],
            ),
            (
                15,
                vec![
                    tokens(2004, 40, 0, 0),
                    closed("g1-t2/1"),
                    ended("g1-t2", TurnEnd::Completed),
                ],
            ),
        ],
    );
}

/// Made-up lines.
#[test]
fn texts_follow_each_other() {
    let mut talk = asked(&Plain);
    assert_eq!(
        update(&mut talk, answer("a", "\n\none")),
        [accepted("i1"), said("g1-t1/1", "one")]
    );
    assert_eq!(
        update(&mut talk, answer("a", "\ntwo")),
        [append("g1-t1/1", "\ntwo")]
    );
    assert_eq!(
        update(&mut talk, answer("b", "three")),
        [closed("g1-t1/1"), said("g1-t1/2", "three")]
    );
    let think = chunk("agent_thought_chunk", "b", "hm");
    assert_eq!(
        update(&mut talk, think),
        [closed("g1-t1/2"), thought("g1-t1/3", "hm")]
    );
    // No id is an id of its own.
    let bare = json!({
        "sessionUpdate": "agent_thought_chunk",
        "content": {"type": "text", "text": "x"},
    });
    assert_eq!(
        update(&mut talk, bare.clone()),
        [closed("g1-t1/3"), thought("g1-t1/4", "x")]
    );
    assert_eq!(update(&mut talk, bare), [append("g1-t1/4", "x")]);

    // Nothing is left of the first piece: no item, and the next piece is the first.
    assert_eq!(update(&mut talk, answer("c", "\n\n")), [closed("g1-t1/4")]);
    assert_eq!(
        update(&mut talk, answer("c", "\nfour")),
        [said("g1-t1/5", "four")]
    );
    // A sequence cut between two pieces.
    assert_eq!(
        update(&mut talk, answer("c", "a\u{1b}[3")),
        [append("g1-t1/5", "a")]
    );
    assert_eq!(
        update(&mut talk, answer("c", "1mb")),
        [append("g1-t1/5", "b")]
    );
    let image = json!({
        "sessionUpdate": "agent_message_chunk",
        "messageId": "c",
        "content": {"type": "image", "data": "AAAA"},
    });
    let hidden = ChatItemBody::Hidden {
        name: "image".into(),
    };
    assert_eq!(
        update(&mut talk, image),
        [closed("g1-t1/5"), item("g1-t1/6", false, hidden)]
    );
    // A tool call closes the text, and so does the end.
    assert_eq!(
        update(&mut talk, answer("c", "five")),
        [said("g1-t1/7", "five")]
    );
    let call = json!({"sessionUpdate": "tool_call", "toolCallId": "1", "status": "pending"});
    assert_eq!(update(&mut talk, call), [closed("g1-t1/7")]);
}

/// Another conversation's lines, and content of a conversation that is being ended.
#[test]
fn content_of_another_or_of_an_ended_conversation_is_left_out() {
    let mut talk = opened(&Plain);
    talk.feed(instruct("i1", say("hi")));
    let params = json!({"sessionId": "other", "update": answer("a", "theirs")});
    let line = json!({"method": "session/update", "params": params});
    assert_eq!(talk.line(&line), Step::default());
    let mut talk = opened(&Plain);
    talk.feed(Input::Close);
    assert_eq!(update(&mut talk, answer("a", "late")), []);
}
