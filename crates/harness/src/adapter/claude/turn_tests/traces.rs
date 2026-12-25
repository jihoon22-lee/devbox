//! What the recorded traces become.

use super::*;

/// What a line says of instructions and turns: not the items of the model, and the counts only
/// when `counts`.
fn turns(replay: &Replay, line: usize, counts: bool) -> Vec<Event> {
    let kept = |event: &&Event| match event {
        Event::Item(update) => {
            update.turn.is_none() || matches!(update.body, ChatItemBody::Notice { .. })
        }
        Event::Append { .. } | Event::Closed { .. } => false,
        Event::Tokens(_) | Event::Context { .. } => counts,
        _ => true,
    };
    replay.at(line).iter().filter(kept).cloned().collect()
}

fn check(name: &str, rows: &[(usize, Vec<Event>)]) -> Replay {
    let played = replay(name, None, &Play::default());
    for (line, wanted) in rows {
        assert_eq!(&turns(&played, *line, false), wanted, "{name}:{line}");
    }
    played
}

#[test]
fn every_line_gives_these_events() {
    use TurnBy::{Tool, User};
    let one = "81ca3bdd-7427-494d-bbb3-78caa4a9be3d";
    let played = replay("e1_ids", None, &Play::default());
    let lines: Vec<usize> = (played.events.keys().copied())
        .filter(|line| !turns(&played, *line, true).is_empty())
        .collect();
    assert_eq!(lines, [10, 15, 16, 26, 29]);
    assert_eq!(turns(&played, 15, true), [waiting(one)]);
    assert_eq!(
        turns(&played, 16, true),
        [accepted(one), started("g1-t1", User)]
    );
    assert_eq!(
        turns(&played, 26, true),
        [completed("g1-t1"), tokens(1500, 40, 300, 200)]
    );
    let context = Event::Context {
        used: Some(17510),
        size: Some(400_000),
    };
    assert_eq!(turns(&played, 29, true), [context]);

    let second = "3d9a760d-b677-43dc-af85-9d85ab9cbe85";
    check(
        "mid_text",
        &[
            (8, vec![waiting(second)]),
            (11, vec![completed("g1-t1")]),
            (13, vec![accepted(second), started("g1-t2", User)]),
            (17, vec![completed("g1-t2")]),
        ],
    );
    let second = "27f47e86-9e90-41cd-b0f1-bfc534ee521d";
    check(
        "mid_cmd",
        &[
            (10, vec![waiting(second)]),
            (15, vec![accepted(second)]),
            (17, vec![]),
            (18, vec![completed("g1-t1")]),
        ],
    );
    let second = "aaaaaaaa-0000-4000-8000-000000000002";
    let third = "aaaaaaaa-0000-4000-8000-000000000003";
    check(
        "e2_later_in_turn",
        &[
            (18, vec![waiting(second)]),
            (19, vec![waiting(third)]),
            (31, vec![completed("g1-t1")]),
            (33, vec![accepted(second), started("g1-t2", User)]),
            (34, vec![accepted(third)]),
            (44, vec![completed("g1-t2")]),
        ],
    );

    let hello = "67ff0ef6-aa20-489d-8ec3-608c89dcb5ff";
    let unknown = "dde5d91f-dc40-4310-b463-b8a794406369";
    let context = "b970cba8-91c2-472b-8a10-c8aa630494b7";
    let cost = "3194c7c2-4368-4dda-a26a-a91c2be984cd";
    let kinds = check(
        "acc_kinds",
        &[
            (14, vec![accepted(hello)]),
            (17, vec![started("g1-t2", User)]),
            (18, vec![completed("g1-t2")]),
            (23, vec![accepted(unknown)]),
            (26, vec![started("g1-t3", User)]),
            (27, vec![completed("g1-t3")]),
            (32, vec![accepted(context)]),
            (33, vec![]),
            (34, vec![]),
        ],
    );
    for (line, id, name, start) in [
        (36, context, "/context", "## Context Usage"),
        (45, cost, "/cost", "Estimated cost:"),
    ] {
        let events = turns(&kinds, line, false);
        assert_eq!(events.len(), 2, "{events:?}");
        let Event::Item(update) = &events[0] else {
            panic!("not an item: {events:?}");
        };
        assert_eq!(
            (update.key.as_str(), &update.turn, update.open),
            (format!("{id}/output").as_str(), &None, false)
        );
        let ChatItemBody::Tool {
            name: said,
            server,
            input,
            output,
            status,
        } = &update.body
        else {
            panic!("not a tool: {events:?}");
        };
        assert_eq!((said.as_str(), server, input.as_str()), (name, &None, ""));
        assert_eq!(*status, ItemStatus::Done);
        assert!(output.text.starts_with(start), "{}", output.text);
        assert_eq!(events[1], finished(id));
    }

    check(
        "bg_cron",
        &[
            (12, vec![]),
            (13, vec![]),
            (14, vec![started("g1-t2", Tool)]),
            (15, vec![completed("g1-t2")]),
        ],
    );
    check(
        "bg_report",
        &[
            (26, vec![]),
            (27, vec![started("g1-t3", Tool)]),
            (28, vec![completed("g1-t3")]),
        ],
    );
    let ours = "aaaaaaaa-0000-4000-8000-000000000002";
    check(
        "e2_later_in_self",
        &[
            (27, vec![completed("g1-t1")]),
            (32, vec![]),
            (33, vec![]),
            (34, vec![started("g1-t2", Tool)]),
            (35, vec![waiting(ours)]),
            (43, vec![completed("g1-t2")]),
            (44, vec![accepted(ours), started("g1-t3", User)]),
            (54, vec![completed("g1-t3")]),
        ],
    );

    let id = |n: u8| format!("0000000{n}-0000-4000-8000-00000000000{n}");
    let blocked = notice(NoticeLevel::Warning, NoticeCode::Tool, "not this one");
    check(
        "e15_hook",
        &[
            (20, vec![accepted(&id(2)), started("g1-t2", User)]),
            (22, vec![]),
            (
                23,
                vec![ended("g1-t2", failed(FailReason::Other, "not this one"))],
            ),
            (42, vec![accepted(&id(4))]),
            (44, vec![item("g1-t3/n1", Some("g1-t3"), blocked)]),
            (53, vec![completed("g1-t3")]),
        ],
    );
    let left = failed(FailReason::Other, "도구가 다른 대화로 넘어가서 멈췄습니다.");
    check(
        "e9_clear",
        &[
            (20, vec![accepted(&id(2))]),
            (21, vec![]),
            (22, vec![]),
            (23, vec![started("g1-t2", User), ended("g1-t2", left)]),
            (26, vec![returned(&id(3))]),
        ],
    );
}

#[test]
fn the_recorded_failures_and_notices() {
    let notices = |played: &Replay, line: usize| match turns(played, line, false).as_slice() {
        [Event::Item(update)] => (update.key.clone(), update.body.clone()),
        other => panic!("line {line}: {other:?}"),
    };
    let end = |played: &Replay, line: usize| match turns(played, line, false).as_slice() {
        [
            Event::TurnEnded {
                end: TurnEnd::Failed { reason, message },
                ..
            },
        ] => (*reason, message.clone()),
        other => panic!("line {line}: {other:?}"),
    };

    let played = replay("out_400", None, &Play::default());
    for (line, key) in [(7, "g1-t1/n1"), (8, "g1-t1/n2")] {
        let (said, body) = notices(&played, line);
        assert_eq!(said, key);
        let ChatItemBody::Notice { level, code, text } = body else {
            panic!("not a notice");
        };
        assert_eq!((level, code), (NoticeLevel::Info, NoticeCode::Tool));
        assert!(text.starts_with("Switched to Opus 5"), "{text}");
    }
    let message = "API Error: 400 scripted invalid_request_error".to_owned();
    assert_eq!(end(&played, 10), (FailReason::Other, message));
    let played = replay("out_400_too_long", None, &Play::default());
    assert_eq!(end(&played, 8).0, FailReason::ContextFull);

    for (name, first, second, reason) in [
        (
            "out_401",
            "401 authentication_failed (1/2)",
            "401 authentication_failed (2/2)",
            FailReason::SignIn,
        ),
        (
            "out_429",
            "429 rate_limit (1/2)",
            "429 rate_limit (2/2)",
            FailReason::UsageLimit,
        ),
        (
            "out_529",
            "529 overloaded (1/2)",
            "529 overloaded (2/2)",
            FailReason::Server,
        ),
    ] {
        let played = replay(name, None, &Play::default());
        for (line, text) in [(7, first), (8, second)] {
            let body = notice(NoticeLevel::Warning, NoticeCode::Retrying, text);
            assert_eq!(
                notices(&played, line),
                ("g1-t1/retry".into(), body),
                "{name}"
            );
        }
        assert_eq!(end(&played, 10).0, reason, "{name}");
    }

    let played = replay("out_refusal", None, &Play::default());
    let (_, body) = notices(&played, 7);
    assert!(matches!(
        body,
        ChatItemBody::Notice {
            level: NoticeLevel::Info,
            code: NoticeCode::Tool,
            ..
        }
    ));
    assert_eq!(end(&played, 12).0, FailReason::Other);
    let played = replay("out_max_tokens", None, &Play::default());
    assert_eq!(end(&played, 14).0, FailReason::Other);

    let played = replay("e32_tokens", None, &Play::default());
    for (line, count) in [
        (25, tokens(333, 12, 3, 30)),
        (39, tokens(1333, 13, 3, 30)),
        (66, tokens(51336, 46, 3, 30)),
    ] {
        assert!(played.at(line).contains(&count), "{:?}", played.at(line));
    }
    let resumed = replay("e32_tokens", Some("resumed"), &Play::default());
    assert!(resumed.at(85).contains(&tokens(3, 3, 0, 0)));
}
