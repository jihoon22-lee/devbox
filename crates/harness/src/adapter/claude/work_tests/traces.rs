//! What the recorded traces become.

use super::*;
use crate::adapter::claude::replay::{Play, Replay, replay};

fn turn(turn: &Option<String>) -> &str {
    turn.as_deref().unwrap_or("-")
}

/// An event of turns, items, requests or work, as one line of text.
fn text(event: &Event) -> Option<String> {
    Some(match event {
        Event::Item(update) => {
            let kind = match &update.body {
                ChatItemBody::Command { .. } => "Command",
                ChatItemBody::Tool { .. } => "Tool",
                ChatItemBody::Request(_) => "Request",
                ChatItemBody::Notice { .. } => "Notice",
                _ => return None,
            };
            let open = if update.open { "" } else { " closed" };
            format!("{kind} {} {}{open}", update.key, turn(&update.turn))
        }
        Event::Append { key, text } => format!("Append {key} {text}"),
        Event::Closed { key, status } => format!("Closed {key} {status:?}"),
        Event::Work(None) => "Work?".into(),
        Event::Work(Some(work)) => {
            let work: Vec<String> = work
                .iter()
                .map(|work| {
                    let inside = if work.process { "" } else { " inside" };
                    format!("{}|{}{inside}", work.command, turn(&work.turn))
                })
                .collect();
            format!("Work[{}]", work.join(", "))
        }
        Event::TurnStarted { turn, by, .. } => format!("TurnStarted {turn} {by:?}"),
        Event::TurnEnded { turn, end } => {
            let end = format!("{end:?}");
            format!("TurnEnded {turn} {}", end.split(' ').next().unwrap_or(""))
        }
        Event::RequestClosed { request } => format!("RequestClosed {request}"),
        _ => return None,
    })
}

fn told(replay: &Replay, line: usize) -> Vec<String> {
    let mut told: Vec<String> = replay.at(line).iter().filter_map(text).collect();
    // The text of the report is long and said by the tool; its start names it.
    for said in &mut told {
        if let Some(at) = said.find(" due to an API error") {
            said.truncate(at);
        }
    }
    told
}

/// The requests of ours written on a line, but for the question of the context.
fn wrote(replay: &Replay, line: usize) -> Vec<Value> {
    let of_line = replay.writes.iter().filter(|(at, _)| *at == line);
    of_line
        .map(|(_, sent)| sent.clone())
        .filter(|sent| sent["request"]["subtype"] != "get_context_usage")
        .collect()
}

fn check(name: &str, close: usize, rows: &[(usize, &[&str])]) -> Replay {
    let play = Play {
        close,
        ..Play::default()
    };
    let played = replay(name, None, &play);
    for (line, wanted) in rows {
        assert_eq!(told(&played, *line), *wanted, "{name}:{line}");
    }
    // Nothing changes when the state is saved and loaded between the steps.
    let reload = Play {
        reload: true,
        close,
        ..Play::default()
    };
    let again = replay(name, None, &reload);
    assert_eq!(again.events, played.events, "{name} reloaded");
    played
}

/// The reason on the card a line told.
fn reason(replay: &Replay, line: usize) -> String {
    let card = replay.at(line).iter().find_map(|event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Request(card) => Some(card.clone()),
            _ => None,
        },
        _ => None,
    });
    match card.expect("a card").ask {
        ChatAsk::Permission { reason, .. } => reason.unwrap_or_default(),
        other => panic!("{other:?}"),
    }
}

fn subtype(sent: &Value) -> &str {
    sent["request"]["subtype"].as_str().unwrap_or_default()
}

#[test]
fn every_line_gives_these_events() {
    check(
        "bg_report",
        0,
        &[
            (6, &["Command g1-t1/toolu_1_0 g1-t1"]),
            (7, &["Work[test command|- inside]"]),
            (
                8,
                &[
                    "Command g1-t1/toolu_1_0 -",
                    "Work[python3 -c 'import http.server,threading,os; s=http.server.HTTPServer((\"127.0.0.1\",0),http.server.SimpleHTTPRequestHandler); threading.Timer(6,lambda:os._exit(0)).start(); s.serve_forever()'|g1-t1]",
                ],
            ),
            (9, &[]),
            (11, &["TurnEnded g1-t1 Completed"]),
            (20, &["TurnEnded g1-t2 Completed"]),
            (24, &["Closed g1-t1/toolu_1_0 Done"]),
            (25, &["Work[]"]),
            (27, &["TurnStarted g1-t3 Tool"]),
        ],
    );
    let echo = "Work[echo before; sleep 8; echo after|g1-t1]";
    check(
        "e73_long_timeout",
        0,
        &[
            (12, &["Command g1-t1/toolu_1_0 g1-t1"]),
            (16, &[]),
            (17, &["Command g1-t1/toolu_1_0 -", echo]),
            (18, &[]),
            (19, &["Append g1-t1/toolu_1_0 before"]),
            (28, &["TurnEnded g1-t1 Completed"]),
            (31, &["Closed g1-t1/toolu_1_0 Done"]),
            (32, &["Work[]"]),
            (34, &["TurnStarted g1-t2 Tool"]),
        ],
    );
    check(
        "e73_failed",
        0,
        &[
            (
                30,
                &[
                    "Append g1-t1/toolu_1_0 Background command \"test command\" failed with exit code 3",
                    "Closed g1-t1/toolu_1_0 Failed",
                ],
            ),
            (
                69,
                &[
                    "Append g1-t3/toolu_4_0 Agent terminated early",
                    "Closed g1-t3/toolu_4_0 Failed",
                ],
            ),
        ],
    );
    let played = check(
        "e52_bg_sub",
        0,
        &[
            (14, &["Work[look around|- inside]"]),
            (
                15,
                &["Tool g1-t1/toolu_1_0 -", "Work[look around|g1-t1 inside]"],
            ),
            (17, &[]),
            (27, &["Command g1-t1/toolu_3_0 -"]),
            (29, &["TurnEnded g1-t1 Completed"]),
            (
                45,
                &[
                    "Append g1-t1/toolu_1_0 sub done",
                    "Closed g1-t1/toolu_1_0 Done",
                ],
            ),
            (46, &["Work[]"]),
            (48, &["TurnStarted g1-t2 Tool"]),
        ],
    );
    assert!(wrote(&played, 27).is_empty());

    let asks = "g1-afca27aa-94d3-46b9-a83d-61ac86638d46";
    let card = |turn: &str| format!("Request {asks} {turn}");
    let (open, moved) = (card("g1-t1"), card("-"));
    let closes = format!("RequestClosed {asks}");
    let played = check(
        "e74_sub_waits_auto",
        0,
        &[
            (12, &["Tool g1-t1/toolu_1_0 g1-t1"]),
            (19, &["Command g1-t1/toolu_2_0 g1-t1"]),
            (20, &[&open]),
            (21, &[]),
            (22, &[]),
            (23, &[]),
            (24, &[]),
            (
                25,
                &[
                    "Tool g1-t1/toolu_1_0 -",
                    "Command g1-t1/toolu_2_0 -",
                    &moved,
                    "Work[look around|g1-t1 inside]",
                ],
            ),
            (26, &[]),
            (27, &[]),
            (36, &["TurnEnded g1-t1 Completed"]),
            (41, &[&closes]),
            (
                45,
                &[
                    "Append g1-t1/toolu_1_0 sub done",
                    "Closed g1-t1/toolu_1_0 Done",
                ],
            ),
            (48, &["TurnStarted g1-t2 Tool"]),
        ],
    );
    let only = "Claude Code가 따로 맡긴 일이 묻습니다. [거절하고 중단]은 그 일만 멈춥니다.";
    assert_eq!(reason(&played, 25).lines().next(), Some(only));
    let done = played.at(42).iter().find_map(|event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Command {
                status,
                exit_code,
                output,
                ..
            } => Some((*status, *exit_code, output.text.clone())),
            _ => None,
        },
        _ => None,
    });
    // A subagent's result has no details, so no exit code is claimed.
    let (status, exit_code, output) = done.expect("the command");
    assert_eq!(
        (status, exit_code, output.as_str()),
        (ItemStatus::Done, None, "1")
    );

    check(
        "e73_sub_timeout",
        0,
        &[
            (19, &["Command g1-t1/toolu_2_0 g1-t1"]),
            (
                21,
                &[
                    "Command g1-t1/toolu_2_0 -",
                    "Work[echo before; sleep 9; echo after|g1-t1]",
                ],
            ),
            (23, &[]),
            (25, &["Closed g1-t1/toolu_2_0 Stopped"]),
            (26, &["Work[]"]),
            (
                29,
                &[
                    "Append g1-t1/toolu_1_0 sub done",
                    "Closed g1-t1/toolu_1_0 Done",
                ],
            ),
        ],
    );
    check(
        "e73_sub_bg_cmd",
        0,
        &[
            (
                31,
                &["Work[look around|g1-t1 inside, test command|- inside]"],
            ),
            (
                32,
                &["Work[look around|g1-t1 inside, sleep 5; echo late|-]"],
            ),
            (33, &[]),
            (
                36,
                &[
                    "Append g1-t1/toolu_1_0 sub done",
                    "Closed g1-t1/toolu_1_0 Done",
                ],
            ),
            (37, &["Work[sleep 5; echo late|-]"]),
            (53, &["Closed g1-t1/toolu_3_0 Done"]),
            (54, &["Work[]"]),
            (55, &["Work[look around|- inside]"]),
            (56, &[]),
            (57, &[]),
            (58, &[]),
            (59, &[]),
            (60, &["Work[]"]),
            (62, &["TurnStarted g1-t3 Tool"]),
        ],
    );
    check(
        "e76_mcp_slow",
        0,
        &[
            (
                31,
                &[
                    "Tool g1-t2/toolu_2_0 -",
                    "Work[my srv/approve|g1-t2 inside]",
                ],
            ),
            (32, &[]),
            (44, &["Closed g1-t2/toolu_2_0 Done"]),
            (82, &["Closed g1-t4/toolu_5_0 Failed"]),
        ],
    );
    let monitor = check(
        "e76_monitor",
        0,
        &[
            (18, &[]),
            (
                53,
                &[
                    "Append g1-t1/toolu_1_0 Monitor \"ticks\" stream ended",
                    "Closed g1-t1/toolu_1_0 Done",
                ],
            ),
        ],
    );
    for line in [33, 43] {
        let by_tool = |e: &Event| {
            matches!(
                e,
                Event::TurnStarted {
                    by: TurnBy::Tool,
                    ..
                }
            )
        };
        assert!(monitor.at(line).iter().any(by_tool), "{line}");
    }
    check(
        "e76_workflow",
        0,
        &[
            (18, &[]),
            (
                36,
                &[
                    "Append g1-t1/toolu_1_0 Dynamic workflow \"d\" completed",
                    "Closed g1-t1/toolu_1_0 Done",
                ],
            ),
        ],
    );
    check(
        "bg_interrupt",
        0,
        &[
            (25, &["Closed g1-t2/toolu_3_0 Stopped"]),
            (27, &["TurnEnded g1-t2 Interrupted"]),
            (33, &["Closed g1-t1/toolu_1_0 Stopped"]),
            (34, &["Work[]"]),
        ],
    );
    let played = check(
        "e52_bg_sub_turn",
        0,
        &[
            (
                29,
                &[
                    "Closed g1-t1/toolu_3_0 Stopped",
                    "Closed g1-t1/toolu_1_0 Stopped",
                ],
            ),
            (30, &["Work[]"]),
            (37, &["TurnEnded g1-t1 Interrupted"]),
        ],
    );
    let active = works(played.at(14));
    assert!(active[0].as_ref().expect("work")[0].subagent);
    let answered = |event: &Event| {
        matches!(event, Event::Item(update)
            if !update.open && matches!(update.body, ChatItemBody::Answer { .. }))
    };
    assert!(played.at(32).iter().any(answered), "{:?}", played.at(32));

    let played = check(
        "bg_stop_task",
        0,
        &[
            (17, &["Closed g1-t1/toolu_1_0 Stopped"]),
            (18, &["Work[]"]),
            (19, &[]),
        ],
    );
    let stop = wrote(&played, 15);
    assert_eq!(stop.len(), 1, "{stop:?}");
    let request = json!({"subtype": "stop_task", "task_id": "bif8b10ti"});
    assert_eq!(stop[0]["request"], request);

    let asks = "RequestClosed g1-060154e6-15bd-4dd8-9be0-ed99206a025a";
    let played = check(
        "e53_stop_agent",
        0,
        &[
            (36, &[asks]),
            (
                38,
                &[
                    "Closed g1/toolu_4_0 Stopped",
                    "Closed g1-t1/toolu_1_0 Stopped",
                ],
            ),
            (39, &["Work[]"]),
        ],
    );
    assert_eq!(subtype(&wrote(&played, 35)[0]), "stop_task");
    assert!(wrote(&played, 53).is_empty());

    check(
        "e53_deny_stop",
        0,
        &[
            (46, &["Closed g1/toolu_4_0 Stopped"]),
            (49, &["Closed g1-t1/toolu_1_0 Stopped"]),
            (50, &["Work[]"]),
            (77, &["TurnEnded g1-t2 Completed"]),
        ],
    );
    check(
        "e78_deny_sub",
        0,
        &[
            (36, &["Closed g1/toolu_4_0 Refused"]),
            (
                39,
                &[
                    "Append g1-t1/toolu_1_0 sub done",
                    "Closed g1-t1/toolu_1_0 Done",
                ],
            ),
            (40, &["Work[]"]),
            (42, &["TurnStarted g1-t2 Tool"]),
        ],
    );
    let cron = "0 5 * * * · do it|- inside";
    let both = format!("Work[sleep 6; echo bg|g1-t1, {cron}]");
    let one = format!("Work[{cron}]");
    let played = check(
        "e16_work",
        0,
        &[
            (
                26,
                &["Command g1-t1/toolu_2_0 -", "Work[sleep 6; echo bg|g1-t1]"],
            ),
            (39, &[&both]),
            (40, &[]),
            (55, &[]),
            (68, &["Closed g1-t1/toolu_2_0 Done"]),
            (69, &[&one]),
            (71, &["TurnStarted g1-t3 Tool"]),
        ],
    );
    let second = wrote(&played, 36);
    assert_eq!(second.len(), 1, "{second:?}");
    assert_eq!(subtype(&second[0]), "initialize");
    let ids = |line: usize| -> Vec<String> {
        let work = works(played.at(line)).pop().flatten().expect("work");
        work.into_iter().map(|work| work.id).collect()
    };
    assert_eq!(ids(39), ["bc8v47gjc", "cron:ec45631d"]);

    let played = check(
        "e26_stop_cron",
        0,
        &[(28, &[&one]), (30, &["Notice g1/n1 - closed"])],
    );
    assert_eq!(
        works(played.at(28))[0].as_ref().expect("work")[0].id,
        "cron:4942ba64"
    );
    assert!(wrote(&played, 30).is_empty());
    let text = "Claude Code의 예약은 여기서 끝낼 수 없습니다. 지우라고 지시하세요.";
    let body = ChatItemBody::Notice {
        level: NoticeLevel::Info,
        code: NoticeCode::Tool,
        text: text.into(),
    };
    assert!(matches!(&played.at(30)[0], Event::Item(update) if update.body == body));

    let played = check("bg_interrupt", 13, &[]);
    assert_eq!(played.process, [(13, ProcessStep::Terminate)].into());
    assert!(wrote(&played, 13).is_empty());

    let asks = "RequestClosed g1-cee0d20e-f315-44b8-9ab2-0ec008dcb210";
    let played = check("e52_bg_sub_ours", 49, &[(50, &[asks]), (53, &["Work[]"])]);
    assert_eq!(subtype(&wrote(&played, 49)[0]), "interrupt");
    let stopped = told(&played, 52);
    assert_eq!(stopped.len(), 2, "{stopped:?}");
    assert!(
        stopped
            .iter()
            .all(|e| e.starts_with("Closed ") && e.ends_with(" Stopped"))
    );
    assert_eq!(played.process, [(54, ProcessStep::CloseInput)].into());
}
