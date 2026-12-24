//! The items of the recorded traces.

use super::*;

#[test]
fn every_block_gives_these_items() {
    use ChatFileChange::{Add, Edit, Write};
    use ItemStatus::{Done, Failed, Refused, Running, Stopped};

    let said = "I will run two commands.";
    let a = "g1-t1/toolu_1_0";
    let b = "g1-t1/toolu_1_1";
    let blocks = played("out_blocks");
    let between: Vec<(usize, Vec<Event>)> = (blocks.events.keys().copied())
        .filter(|line| (5..32).contains(line))
        .map(|line| (line, items(&blocks, line)))
        .filter(|(_, events)| !events.is_empty())
        .collect();
    let done = |key: &str, line: &str, out: &str| {
        item(key, "g1-t1", false, command(line, Done, Some(0), out))
    };
    assert_eq!(
        between,
        [
            (9, vec![first("1:0", true, answer(said))]),
            (10, vec![first("1:0", false, answer(said))]),
            (14, vec![first("toolu_1_0", true, running("echo a"))]),
            (18, vec![first("toolu_1_1", true, running("echo b"))]),
            (22, vec![done(b, "echo b", "b")]),
            (23, vec![done(a, "echo a", "a")]),
            (27, vec![first("2:0", true, answer("both done"))]),
            (28, vec![first("2:0", false, answer("both done"))]),
        ]
    );

    let sleep = "python3 -c 'import time; time.sleep(4)'";
    check(
        "mid_cmd",
        &[
            (13, vec![done(a, sleep, "")]),
            (16, vec![first("2:0", false, answer("answer to second"))]),
        ],
    );

    let second = |key: &str, turn: &str, text: &str| item(key, turn, true, answer(text));
    let full = "let me think about it";
    check(
        "e4_thinking",
        &[
            (12, vec![first("1:0", true, thinking("let me thi"))]),
            (14, vec![append("g1-t1/1:0", "nk about it")]),
            (16, vec![first("1:0", false, thinking(full))]),
            (19, vec![first("1:1", true, answer("answer"))]),
            (20, vec![first("1:1", false, answer("answer"))]),
            (34, vec![]),
            (37, vec![second("g1-t2/1:1", "g1-t2", "answer two")]),
            (51, vec![]),
            (54, vec![second("g1-t3/1:1", "g1-t3", "answer three")]),
        ],
    );

    let retry = Event::Item(ItemUpdate {
        key: "g1-t1/retry".into(),
        turn: Some("g1-t1".into()),
        open: false,
        body: ChatItemBody::Notice {
            level: NoticeLevel::Warning,
            code: NoticeCode::Retrying,
            text: "unknown (1/1)".into(),
        },
    });
    check(
        "out_cut",
        &[
            (9, vec![first("1:0", true, answer("partial"))]),
            (11, vec![]),
            (12, vec![retry]),
            (15, vec![first("1:0", true, answer("partial"))]),
            (18, vec![first("1:0", false, answer("partial"))]),
        ],
    );

    let marker = "echo ran > marker";
    let key = "g1-t1/toolu_3_0";
    let cut = check(
        "out_cut_tool",
        &[
            (16, vec![first("toolu_3_0", true, running(marker))]),
            (17, vec![done(key, marker, "")]),
            (21, vec![first("4:0", true, answer("done"))]),
        ],
    );
    let commands = cut.all().filter(|event| {
        matches!(event, Event::Item(update) if matches!(update.body, ChatItemBody::Command { .. }))
    });
    assert_eq!(commands.count(), 2);

    let sub = played("out_subagent");
    let agent = "g1-t1/toolu_1_0";
    assert_eq!(tool_at(&sub, 10), (agent.into(), "Agent".into(), None));
    let inside = "echo inside-subagent";
    let inner = "g1-t1/toolu_2_0";
    assert_eq!(items(&sub, 17), [first("toolu_2_0", true, running(inside))]);
    // A subagent's line cannot tell a code that is no failure.
    let inner_done = command(inside, Done, None, "inside-subagent");
    assert_eq!(items(&sub, 18), [item(inner, "g1-t1", false, inner_done)]);
    assert_eq!(
        items(&sub, 21),
        [append(agent, "subagent says done"), closed(agent, Done)]
    );
    assert!(
        !sub.all().any(|event| matches!(event, Event::Item(update)
            if matches!(&update.body, ChatItemBody::Answer { text, .. } if text.contains("subagent says")))),
        "a subagent's answer is not an item"
    );

    let path = "/fixture/work/s.txt";
    let written = "@@ -0,0 +1,2 @@\n+a\n+b\n";
    let failed = command("echo out; exit 4", Failed, Some(4), "out");
    let sub = check(
        "e75_sub_files",
        &[
            (
                19,
                vec![first(
                    "toolu_2_0",
                    true,
                    files(path, Write, written, Running),
                )],
            ),
            (20, vec![closed("g1-t1/toolu_2_0", Done)]),
            (
                22,
                vec![first(
                    "toolu_3_0",
                    true,
                    files(path, Edit, "-b\n+B\n", Running),
                )],
            ),
            (23, vec![closed("g1-t1/toolu_3_0", Done)]),
            (
                28,
                vec![first("toolu_5_0", true, running("echo out; exit 4"))],
            ),
            (29, vec![first("toolu_5_0", false, failed)]),
            (32, vec![append(agent, "sub done"), closed(agent, Done)]),
        ],
    );
    assert_eq!(tool_at(&sub, 25).1, "Read");
    assert!(matches!(
        items(&sub, 26).as_slice(),
        [Event::Append { .. }, Event::Closed { status: Done, .. }]
    ));

    let results = played("e51_command_results");
    for (line, status, code, out) in [
        (16, Failed, 3, "out\nerr"),
        (39, Done, 0, "out\nerr"),
        (62, Done, 0, ""),
        (
            133,
            Failed,
            127,
            "(eval):1: command not found: no-such-command-here",
        ),
        (202, Done, 0, "red"),
    ] {
        match items(&results, line).as_slice() {
            [Event::Item(update)] => match &update.body {
                ChatItemBody::Command {
                    status: said,
                    exit_code,
                    output,
                    ..
                } => assert_eq!(
                    (update.open, *said, *exit_code, output.text.as_str()),
                    (false, status, Some(code), out),
                    "{line}"
                ),
                other => panic!("{line}: {other:?}"),
            },
            other => panic!("{line}: {other:?}"),
        }
    }
    // The tool kept the rest of this output in a file.
    let [Event::Item(long)] = &items(&results, 85)[..] else {
        panic!("85");
    };
    assert!(
        matches!(&long.body, ChatItemBody::Command { output, .. }
            if output.left_out == 160_893 - 2_003 && output.text.starts_with("line 1 of a long output")),
        "{long:?}"
    );
    assert!(matches!(
        items(&results, 156).as_slice(),
        [Event::Append { .. }, Event::Closed { status: Done, .. }]
    ));
    assert!(matches!(
        items(&results, 179).as_slice(),
        [Event::Append { text, .. }, Event::Closed { status: Failed, .. }]
            if text.starts_with("File does not exist. ")
    ));
    let new = "/fixture/work/new.txt";
    let old = "/fixture/work/old.txt";
    let book = "/fixture/work/n.ipynb";
    let two = "@@ -0,0 +1,2 @@\n+one\n+two\n";
    let patch = "@@ -1,4 +1,5 @@\n a\n-b\n-c\n+B\n+C\n+C2\n d\n";
    let edit = "-b\n-c\n+B\n+C\n+C2\n";
    let at = |replay: &Replay, line: usize| match items(replay, line).as_slice() {
        [Event::Item(update)] => (update.open, update.body.clone()),
        other => panic!("{line}: {other:?}"),
    };
    let edits = played("e8_files");
    for (line, open, body) in [
        (12, true, files(new, Write, two, Running)),
        (18, false, files(new, Add, two, Done)),
        (46, true, files(old, Edit, edit, Running)),
        (52, false, files(old, Edit, patch, Done)),
        (80, true, files(book, Edit, "+print(2)\n", Running)),
        (86, false, files(book, Edit, "-print(1)\n+print(2)\n", Done)),
    ] {
        assert_eq!(at(&edits, line), (open, body), "{line}");
    }
    let (fetch, name, _) = tool_at(&edits, 130);
    assert_eq!(name, "WebFetch");
    assert_eq!(
        items(&edits, 136),
        [
            append(&fetch, "connect ECONNREFUSED 127.0.0.1:9"),
            closed(&fetch, Failed)
        ]
    );

    let mcp = played("e31_mcp_tool");
    let (key, name, server) = tool_at(&mcp, 27);
    assert_eq!(
        (name.as_str(), server.as_deref()),
        ("approve", Some("my_srv"))
    );
    assert!(matches!(
        items(&mcp, 33).as_slice(),
        [Event::Append { key: said, .. }, Event::Closed { status: Done, .. }] if *said == key
    ));

    check("permio_deny", &[(11, vec![closed(a, Refused)])]);
    check("int_ctl_command", &[(21, vec![closed(a, Stopped)])]);
    check(
        "e46_sub_perm",
        &[
            (54, vec![closed("g1-t2/toolu_6_0", Stopped)]),
            (57, vec![closed("g1-t2/toolu_5_0", Stopped)]),
        ],
    );
    let two = check(
        "e47_two_at_once",
        &[
            (34, vec![closed(a, Stopped)]),
            (35, vec![closed(b, Stopped)]),
            (
                41,
                vec![
                    closed("g1-t1/toolu_2_0", Stopped),
                    closed("g1-t1/toolu_3_0", Stopped),
                ],
            ),
        ],
    );
    assert!(two.at(41).contains(&Event::TurnEnded {
        turn: "g1-t1".into(),
        end: TurnEnd::Interrupted
    }));
    let ended = played("end_term_command");
    match items(&ended, 8).as_slice() {
        [Event::Item(update)] => assert!(
            matches!(&update.body, ChatItemBody::Command { status: Failed, exit_code: Some(137), output, .. }
                if output.text.is_empty()),
            "{update:?}"
        ),
        other => panic!("{other:?}"),
    }
}
