//! The recorded requests.

use super::super::replay::{Play, Replay, TRACES, fixture, replay};
use super::*;

fn played(name: &str) -> Replay {
    replay(name, &Play::default())
}

fn asked(replay: &Replay, line: usize) -> &ChatRequest {
    let found = replay.at(line).iter().find_map(|event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Request(request) => Some(request),
            _ => None,
        },
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no card at {line}: {:?}", replay.at(line)))
}

fn closed(replay: &Replay, line: usize) -> bool {
    matches!(replay.at(line), [Event::RequestClosed { .. }])
}

fn command_status(replay: &Replay, line: usize) -> Option<ItemStatus> {
    replay.at(line).iter().find_map(|event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Command { status, .. } => Some(*status),
            _ => None,
        },
        _ => None,
    })
}

#[test]
fn a_recorded_command_approval() {
    let replay = played("05-approvals-command");
    assert_eq!(command_status(&replay, 14), Some(ItemStatus::Running));
    use ChatChoice::{AllowOnce, Refuse, RefuseAndStop};
    assert_eq!(
        asked(&replay, 16).answers,
        [AllowOnce, Refuse, RefuseAndStop]
    );
    assert!(asked(&replay, 16).complete);
    assert!(closed(&replay, 18));
    assert_eq!(command_status(&replay, 20), Some(ItemStatus::Done));
    assert_eq!(command_status(&replay, 42), Some(ItemStatus::Refused));
    assert_eq!(command_status(&replay, 64), Some(ItemStatus::Refused));
    assert!(matches!(
        replay.at(68),
        [
            ..,
            Event::TurnEnded {
                end: TurnEnd::Interrupted,
                ..
            }
        ]
    ));
}

#[test]
fn a_recorded_file_approval_shows_the_changes_that_came_before() {
    let replay = played("05-approvals-filechange");
    let [Event::Item(item)] = replay.at(14) else {
        panic!("{:?}", replay.at(14));
    };
    let ChatItemBody::Files { files, .. } = &item.body else {
        panic!("{item:?}");
    };
    assert_eq!(files[0].change, ChatFileChange::Add);
    assert_eq!(files[0].diff, "@@ -0,0 +1,1 @@\n+x\n");
    let request = asked(&replay, 16);
    let ChatAsk::Permission { files: shown, .. } = &request.ask else {
        panic!("{request:?}");
    };
    assert_eq!(shown, files);
    assert!(request.answers.contains(&ChatChoice::AllowChat));
}

#[test]
fn the_recorded_requests_of_the_server() {
    let replay = played("05-server-requests");
    let fields = |line| match &asked(&replay, line).ask {
        ChatAsk::Question { fields, .. } => fields.clone(),
        other => panic!("{other:?}"),
    };
    let names: Vec<String> = fields(31).into_iter().map(|field| field.name).collect();
    assert_eq!(names, ["colour"]);
    let q1 = &fields(94)[0];
    assert_eq!(
        (q1.name.as_str(), q1.kind, q1.other),
        ("q1", FieldKind::One, true)
    );
    assert!(matches!(
        asked(&replay, 135).ask,
        ChatAsk::Permission {
            action: PermissionAction::Access,
            ..
        }
    ));
    let [Event::Item(notice)] = replay.at(179) else {
        panic!("{:?}", replay.at(179));
    };
    assert!(matches!(
        &notice.body,
        ChatItemBody::Notice { code: NoticeCode::UnknownRequest, text, .. }
            if text == "item/tool/call"
    ));
    let reply = replay.writes.iter().find(|(line, _)| *line == 179);
    assert_eq!(reply.expect("a reply").1["error"]["code"], -32601);
}

#[test]
fn a_recorded_mcp_approval() {
    let replay = played("12-user-config");
    assert!(matches!(
        &asked(&replay, 39).ask,
        ChatAsk::Permission { action: PermissionAction::Tool, subject, .. }
            if subject == "user · ask\n{}"
    ));
    assert!(closed(&replay, 41));
    assert!(replay.at(43).iter().any(|event| matches!(
        event,
        Event::Item(update)
            if matches!(update.body, ChatItemBody::Tool { status: ItemStatus::Failed, .. })
    )));
}

#[test]
fn a_recorded_interrupt_closes_the_request_after_the_turn() {
    let replay = played("04-interrupt-approval");
    assert_eq!(command_status(&replay, 21), Some(ItemStatus::Refused));
    assert!(matches!(
        replay.at(26),
        [
            ..,
            Event::TurnEnded {
                end: TurnEnd::Interrupted,
                ..
            }
        ]
    ));
    assert!(closed(&replay, 27));
    // The late answer writes nothing.
    assert!(replay.writes.iter().all(|(line, _)| *line != 28));
}

/// What the app answers goes out as the recording's client wrote it.
#[test]
fn the_answers_go_out_as_recorded() {
    let mut compared = 0;
    for name in TRACES {
        let replay = played(name);
        for (at, line) in fixture(&format!("{name}.jsonl")).lines().enumerate() {
            let line: Value = serde_json::from_str(line).expect("a trace line");
            let msg = &line["msg"];
            if line["dir"] != "out" || msg.get("result").is_none() {
                continue;
            }
            let Some((_, sent)) = replay.writes.iter().find(|(n, _)| *n == at + 1) else {
                continue;
            };
            assert_eq!(sent, msg, "{name} {}", at + 1);
            compared += 1;
        }
    }
    assert!(compared >= 12, "{compared}");
}
