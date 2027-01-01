//! The requests of the recorded traces.

use super::super::replay::{Play, Replay, replay};
use super::*;

/// The cards and closings of a line.
fn asked(replay: &Replay, line: usize) -> Vec<Event> {
    let asked = |event: &&Event| match event {
        Event::Item(update) => matches!(update.body, ChatItemBody::Request(_)),
        Event::RequestClosed { .. } | Event::Closed { .. } => true,
        _ => false,
    };
    replay.at(line).iter().filter(asked).cloned().collect()
}

struct Card {
    key: String,
    turn: Option<String>,
    request: ChatRequest,
}

fn carded(replay: &Replay, line: usize) -> Card {
    match asked(replay, line).as_slice() {
        [Event::Item(update)] => match &update.body {
            ChatItemBody::Request(request) => Card {
                key: update.key.clone(),
                turn: update.turn.clone(),
                request: request.as_ref().clone(),
            },
            other => panic!("line {line}: {other:?}"),
        },
        other => panic!("line {line}: {other:?}"),
    }
}

fn played(name: &str) -> Replay {
    replay(name, None, &Play::default())
}

fn lines(card: &Card) -> Vec<&str> {
    let reason = permission(&card.request).2;
    reason.unwrap_or_default().split('\n').collect()
}

fn written(replay: &Replay, line: usize) -> Vec<Value> {
    let mine = replay.writes.iter().filter(|(at, _)| *at == line);
    mine.map(|(_, sent)| sent.clone()).collect()
}

fn closed(key: &str, status: ItemStatus) -> Event {
    Event::Closed {
        key: key.into(),
        status,
    }
}

#[test]
fn a_refused_command() {
    let replay = played("permio_deny");
    let card = carded(&replay, 9);
    let id = "3b2e2835-31b2-43d9-a43c-269f8c3f5477";
    assert_eq!(card.key, format!("g1-{id}"));
    assert_eq!(card.turn.as_deref(), Some("g1-t1"));
    let wanted = ChatRequest {
        id: card.key.clone(),
        requester: None,
        about: Some("g1-t1/toolu_1_0".into()),
        ask: ChatAsk::Permission {
            action: PermissionAction::Command,
            subject: "echo ran > marker".into(),
            folder: None,
            files: Vec::new(),
            reason: Some("경로: /fixture/work/marker".into()),
        },
        answers: ONCE.to_vec(),
        options: Vec::new(),
        complete: true,
        state: RequestState::Open,
    };
    assert_eq!(card.request, wanted);
    assert_eq!(written(&replay, 10), [refusal(id)]);
    assert_eq!(asked(&replay, 10), [closes(&card.key)]);
    assert_eq!(
        asked(&replay, 11),
        [closed("g1-t1/toolu_1_0", ItemStatus::Refused)]
    );
}

#[test]
fn an_allowed_command_is_not_asked_again() {
    let replay = played("permio_remember_session");
    let card = carded(&replay, 9);
    assert_eq!(card.request.answers, ALL);
    assert_eq!(
        lines(&card),
        ["This command requires approval", KEEP_COMMAND]
    );
    assert_eq!(asked(&replay, 10), [closes(&card.key)]);
    for line in [19, 20] {
        let cards = asked(&replay, line);
        assert!(
            !cards.iter().any(|event| matches!(event, Event::Item(_))),
            "{cards:?}"
        );
    }
}

#[test]
fn files_and_addresses() {
    let replay = played("e8_files");
    let files = |line: usize| {
        let card = carded(&replay, line);
        let ChatAsk::Permission { files, .. } = &card.request.ask else {
            panic!("line {line}");
        };
        let file = &files[0];
        (file.path.clone(), file.change.clone(), file.diff.clone())
    };
    assert_eq!(
        files(16),
        (
            "/fixture/work/new.txt".into(),
            ChatFileChange::Write,
            "@@ -0,0 +1,2 @@\n+one\n+two\n".into()
        )
    );
    assert_eq!(lines(&carded(&replay, 16))[0], WRITES_ALL);
    assert_eq!(
        files(50),
        (
            "/fixture/work/old.txt".into(),
            ChatFileChange::Edit,
            "-b\n-c\n+B\n+C\n+C2\n".into()
        )
    );
    assert_eq!(lines(&carded(&replay, 84))[0], "cell_id: \"c1\"");
    assert_eq!(
        lines(&carded(&replay, 109))[1],
        "Path is outside allowed working directories"
    );
    let fetch = carded(&replay, 133);
    assert_eq!(permission(&fetch.request).0, PermissionAction::Access);
    assert_eq!(
        permission(&fetch.request).1,
        "127.0.0.1\nhttp://127.0.0.1:9/x"
    );
    assert_eq!(lines(&fetch)[0], "prompt: \"p\"");
    for line in [16, 50, 84, 109, 133] {
        assert_eq!(carded(&replay, line).request.answers, ALL, "{line}");
    }
}

#[test]
fn a_server_tool() {
    let replay = played("e31_mcp_tool");
    let card = carded(&replay, 29);
    assert_eq!(
        permission(&card.request).1.lines().next(),
        Some("my srv · approve")
    );
    assert_eq!(card.request.answers, ALL);
    assert_eq!(asked(&replay, 30), [closes(&card.key)]);
    for line in [52, 56] {
        let cards = asked(&replay, line);
        assert!(
            !cards.iter().any(|event| matches!(event, Event::Item(_))),
            "{cards:?}"
        );
    }
}

#[test]
fn requests_of_subagents() {
    let replay = played("e46_sub_perm");
    let card = carded(&replay, 20);
    assert_eq!(card.turn.as_deref(), Some("g1-t1"));
    assert_eq!(card.request.about.as_deref(), Some("g1-t1/toolu_2_0"));
    assert_eq!(lines(&card)[0], "Claude Code가 따로 맡긴 일이 묻습니다.");
    assert_eq!(asked(&replay, 21), [closes(&card.key)]);

    let replay = played("e47_two_at_once");
    let (one, two) = (carded(&replay, 26), carded(&replay, 29));
    assert_eq!(asked(&replay, 31), [closes(&one.key)]);
    assert_eq!(asked(&replay, 32), [closes(&two.key)]);

    for (name, asks, closing) in [("e52_bg_sub", 37, 40), ("e53_stop_agent", 34, 36)] {
        let replay = played(name);
        let card = carded(&replay, asks);
        assert_eq!(card.turn, None, "{name}");
        assert_eq!(asked(&replay, closing), [closes(&card.key)], "{name}");
    }
    assert_eq!(written(&played("e53_stop_agent"), 53), Vec::<Value>::new());

    let replay = played("e53_deny_stop");
    let written45 = written(&replay, 45);
    let id = written45[0]["response"]["request_id"]
        .as_str()
        .expect("an id");
    assert_eq!(written45, [stopping(id)]);
    assert_eq!(asked(&replay, 45), [closes(&format!("g1-{id}"))]);
    assert!(replay.at(77).iter().any(|event| matches!(
        event,
        Event::TurnEnded {
            end: TurnEnd::Completed,
            ..
        }
    )));

    let replay = played("e78_deny_sub");
    let card = carded(&replay, 34);
    assert_eq!(card.turn, None);
    assert_eq!(written(&replay, 35), [refusal(&card.request.id[3..])]);
    assert_eq!(asked(&replay, 35), [closes(&card.key)]);
    assert_eq!(
        asked(&replay, 36),
        [closed("g1/toolu_4_0", ItemStatus::Refused)]
    );
}

#[test]
fn a_withdrawn_request() {
    let replay = played("int_ctl_perm");
    let card = carded(&replay, 15);
    assert_eq!(asked(&replay, 18), [closes(&card.key)]);
    assert!(matches!(
        asked(&replay, 20)[..],
        [Event::Closed {
            status: ItemStatus::Stopped,
            ..
        }]
    ));
    assert!(replay.at(22).iter().any(|event| matches!(
        event,
        Event::TurnEnded {
            end: TurnEnd::Interrupted,
            ..
        }
    )));
    assert_eq!(replay.at(24), []);
    assert_eq!(written(&replay, 24), Vec::<Value>::new());
}

#[test]
fn a_hook_changes_the_input() {
    let replay = played("e72_hook_changes");
    let command = |line: usize| {
        replay.at(line).iter().find_map(|event| match event {
            Event::Item(update) => match &update.body {
                ChatItemBody::Command { command, .. } => {
                    Some((update.key.clone(), update.open, command.clone()))
                }
                _ => None,
            },
            _ => None,
        })
    };
    let (key, _, before) = command(12).expect("the call");
    assert_eq!(before, "echo ASK");
    let changed = (key, true, "python3 -c 1 # changed".to_owned());
    assert_eq!(command(16), Some(changed));
    assert!(matches!(replay.at(16)[1], Event::Item(_)));
    let card = carded(&replay, 16);
    assert_eq!(lines(&card), ["the hook says ask"]);
    assert_eq!(card.request.answers, ONCE);
    assert!(matches!(
        replay.at(18),
        [Event::Item(update)] if !update.open
    ));
    let [Event::Item(notice), Event::Item(done)] = replay.at(41) else {
        panic!("{:?}", replay.at(41));
    };
    assert_eq!(notice.key, "g1-t2/n1");
    let text = "Claude Code의 훅이 도구의 입력을 바꿔서 실행했습니다. \
        대화에는 바뀌기 전의 입력이 보입니다.";
    assert_eq!(
        notice.body,
        ChatItemBody::Notice {
            level: NoticeLevel::Info,
            code: NoticeCode::Tool,
            text: text.into()
        }
    );
    assert!(matches!(
        &done.body,
        ChatItemBody::Command { command, .. } if command == "echo ALLOW"
    ));
}
