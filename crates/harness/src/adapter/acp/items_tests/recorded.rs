//! The recorded traces.

use super::*;

/// The items, closes, ends and counts of one line.
fn check(traced: &Traced, name: &str, rows: Vec<(usize, Vec<Event>)>) {
    let replay = replay(traced, name);
    for (line, expected) in rows {
        let wanted = |event: &&Event| {
            !matches!(
                event,
                Event::Commands(_) | Event::Context { .. } | Event::Append { .. }
            )
        };
        let events = replay.events.get(&line).into_iter().flatten();
        let events: Vec<Event> = events.filter(wanted).cloned().collect();
        assert_eq!(events, expected, "{name}:{line}");
    }
}

/// The body of the one item of a line.
fn shown(traced: &Traced, name: &str, line: usize) -> ChatItemBody {
    let replay = replay(traced, name);
    body(replay.events.get(&line).map_or(&[], Vec::as_slice))
}

#[test]
fn every_recorded_call_gives_its_events() {
    let mcp = "{\n  \"code\": \"return [await tools.one.whoami({}).catch(e => String(e)), await \
               tools.two.whoami({}).catch(e => String(e))]\"\n}";
    let answered = "[\"Error: Unknown tool 'one.whoami'. Did you mean tools.two.whoami?\",\
                    \"i am two\"]";
    check(
        &OPENCODE,
        "10-mcp-proc2",
        vec![
            (12, vec![accepted("line-11")]),
            (
                13,
                vec![item(
                    "g1-t2/1",
                    true,
                    tool_body("execute", mcp, "", Running),
                )],
            ),
            (14, vec![]),
            (
                15,
                vec![item(
                    "g1-t2/1",
                    false,
                    tool_body("execute", mcp, answered, Done),
                )],
            ),
        ],
    );
    let replayed = replay(&OPENCODE, "10-mcp-proc2");
    assert!(replayed.events[&18].contains(&tokens(3012, 60, 0, 0)));

    let line = "sleep 303; touch fg";
    let folder = Some("/fixture/1/work");
    let stopped = ChatItemBody::Command {
        command: line.into(),
        folder: folder.map(str::to_owned),
        output: output("Cancelled"),
        exit_code: None,
        status: Failed,
    };
    check(
        &OPENCODE,
        "11-sigterm-during-command",
        vec![
            (8, vec![accepted("line-5")]),
            (
                9,
                vec![item("g1-t1/1", true, command(line, folder, Running))],
            ),
            (10, vec![]),
            (11, vec![item("g1-t1/1", false, stopped)]),
            (12, vec![ended("g1-t1", TurnEnd::Interrupted)]),
        ],
    );

    let edits = |line| shown(&OPENCODE, "13-edits", line);
    let path = "/fixture/1/work/a.txt";
    let one = |change, diff, status| files(vec![file(path, change, diff)], status);
    let written = "@@ -0,0 +1,3 @@\n+one\n+two\n+three\n";
    assert_eq!(edits(9), one(ChatFileChange::Write, written, Running));
    assert_eq!(edits(10), one(ChatFileChange::Add, written, Done));
    let replaced = "@@\n-two\n+TWO\n";
    assert_eq!(edits(16), one(ChatFileChange::Edit, replaced, Running));
    let whole = "@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n";
    assert_eq!(edits(17), one(ChatFileChange::Edit, whole, Done));
    let missing = "@@\n-nothere\n+x\n";
    assert_eq!(edits(23), one(ChatFileChange::Edit, missing, Running));
    assert_eq!(edits(24), one(ChatFileChange::Edit, missing, Failed));
    let again = "@@ -0,0 +1,2 @@\n+one\n+zwei\n";
    assert_eq!(edits(30), one(ChatFileChange::Write, again, Running));
    assert_eq!(edits(31), one(ChatFileChange::Write, again, Done));
    for (line, name) in [(37, "read"), (44, "grep"), (51, "glob")] {
        for (line, expected) in [(line, Running), (line + 1, Done)] {
            let ChatItemBody::Tool {
                name: shown,
                status,
                ..
            } = edits(line)
            else {
                panic!("a tool at {line}");
            };
            assert_eq!((shown.as_str(), status), (name, expected));
        }
    }
    assert_eq!(edits(58), plan("[ ] x"));
    assert_eq!(edits(59), plan("[ ] x"));
    let ChatItemBody::Tool { status, .. } = edits(66) else {
        panic!("webfetch");
    };
    assert_eq!(status, Failed);
    let replayed = replay(&OPENCODE, "13-edits");
    assert!(replayed.events[&69].contains(&tokens(18342, 360, 0, 0)));

    let steps = "[~] First step\n[ ] Second step";
    check(
        &ANTIGRAVITY,
        "03-plan-subagent",
        vec![(
            9,
            vec![accepted("line-5"), item("g1-t1/1", false, plan(steps))],
        )],
    );
    let subagent = |status| {
        let ChatItemBody::Tool {
            name,
            output,
            status: now,
            ..
        } = shown(&ANTIGRAVITY, "03-plan-subagent", status)
        else {
            panic!("a tool");
        };
        (name, output.text, now)
    };
    let name = || "invoke_subagent".to_owned();
    assert_eq!(subagent(16), (name(), String::new(), Running));
    assert_eq!(subagent(17), (name(), String::new(), Done));
    let replayed = replay(&ANTIGRAVITY, "03-plan-subagent");
    assert!(replayed.events[&22].contains(&tokens(5025, 100, 0, 0)));

    let skip = |line| shown(&ANTIGRAVITY, "08-approval-skip-flag", line);
    assert_eq!(skip(9), command("touch mark", None, Running));
    assert_eq!(skip(10), finished("touch mark", "", Some(0), Done));
    let w = "/fixture/1/work/w.txt";
    let added = "@@ -0,0 +1,1 @@\n+x\n";
    let one = |change, status| files(vec![file(w, change, added)], status);
    assert_eq!(skip(16), one(ChatFileChange::Write, Running));
    assert_eq!(skip(17), one(ChatFileChange::Add, Done));

    let timer = replay(&ANTIGRAVITY, "11-timer");
    let kinds = |line: usize| -> Vec<&str> {
        let events = timer.events[&line].iter().filter_map(|event| match event {
            Event::Item(item) => Some(item.body.kind()),
            Event::Closed { .. } => Some("closed"),
            Event::TurnEnded { .. } => Some("ended"),
            _ => None,
        });
        events.collect()
    };
    assert_eq!(kinds(13), ["tool"]);
    assert_eq!(kinds(14), ["answer"]);
    assert_eq!(kinds(17), ["closed", "tool"]);
    assert_eq!(kinds(18), ["answer"]);
    assert_eq!(kinds(20), ["closed", "ended"]);

    let invalid = "invalid arguments:\n- missing property 'toolSummary'";
    let after = replay(&ANTIGRAVITY, "13-error-after-tool");
    let failed = finished("echo hi", invalid, None, Failed);
    check(
        &ANTIGRAVITY,
        "13-error-after-tool",
        vec![(9, vec![accepted("line-5"), item("g1-t1/1", false, failed)])],
    );
    let ends: Vec<(usize, Option<FailReason>)> = after
        .events
        .iter()
        .flat_map(|(line, events)| events.iter().map(move |event| (*line, event)))
        .filter_map(|(line, event)| match event {
            Event::TurnEnded {
                end: TurnEnd::Failed { reason, message },
                ..
            } => {
                assert!(message.contains("Error "), "{message}");
                Some((line, Some(*reason)))
            }
            Event::TurnEnded { .. } => Some((line, None)),
            _ => None,
        })
        .collect();
    let expected = [
        (11, Some(FailReason::Server)),
        (17, Some(FailReason::SignIn)),
        (21, None),
    ];
    assert_eq!(ends, expected);
    assert!(after.events[&11].contains(&tokens(1001, 20, 0, 0)));
}
