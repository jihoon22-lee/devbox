//! Turns: what each recorded trace becomes, and what the traces do not have. Items are in
//! `items.rs`.

mod delegate;
mod items;
mod quota;
mod settings;
mod steer;

use super::open_tests::{Drive, hi, open_of, user_layer};
use super::replay::{Play, Replay, TRACES, replay};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

#[test]
fn every_trace_keeps_the_contract_and_reloads_the_same() {
    for name in TRACES {
        let plain = replay(name, &Play::default());
        let reloaded = replay(
            name,
            &Play {
                reload: true,
                ..Play::default()
            },
        );
        assert_eq!(plain.events, reloaded.events, "{name}");
        assert_eq!(plain.writes, reloaded.writes, "{name}");
    }
}

fn played(name: &str) -> Replay {
    replay(name, &Play::default())
}

fn update(event: &Event) -> &ItemUpdate {
    match event {
        Event::Item(update) => update,
        other => panic!("not an item: {other:?}"),
    }
}

fn answer(text: &str) -> ChatItemBody {
    ChatItemBody::Answer {
        text: text.into(),
        questions: Vec::new(),
    }
}

fn append(key: &str, text: &str) -> Event {
    Event::Append {
        key: key.into(),
        text: text.into(),
    }
}

fn accepted(id: &str) -> Event {
    Event::Accepted {
        instruction: id.into(),
    }
}

fn failed(events: &[Event]) -> FailReason {
    let found = events.iter().find_map(|event| match event {
        Event::TurnEnded {
            end: TurnEnd::Failed { reason, .. },
            ..
        } => Some(*reason),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no failed turn in {events:?}"))
}

#[test]
fn a_simple_turn_has_these_events_and_no_others() {
    let replay = played("01-startup-simple-turn");
    let turn = "01a2a2a9-964a-7d72-842d-f5d3ff3a7cba";
    let key = format!("{turn}/m1");
    let item = |open: bool, text: &str| {
        Event::Item(ItemUpdate {
            key: key.clone(),
            turn: Some(turn.into()),
            open,
            body: answer(text),
        })
    };
    let notice = Event::Item(ItemUpdate {
        key: "g1/warning/1".into(),
        turn: None,
        open: false,
        body: ChatItemBody::Notice {
            level: NoticeLevel::Info,
            code: NoticeCode::Tool,
            text: "Model metadata for `gpt-5.2-codex` not found. Defaulting to fallback \
                   metadata; this can degrade performance and cause issues."
                .into(),
        },
    });
    let expected = [
        (0, vec![Event::Commands(Vec::new())]),
        (
            10,
            vec![
                Event::Opened {
                    conversation: "01a2a2a9-9637-77b0-a452-d202070a6b01".into(),
                    version: Some("0.180.0".into()),
                    replaced: false,
                },
                Event::Reported(ReportedSettings {
                    model: Some("gpt-5.2-codex".into()),
                    effort: None,
                    permission: Some(ReportedPermission {
                        value: None,
                        detail: "never · workspaceWrite".into(),
                    }),
                }),
            ],
        ),
        (13, vec![notice]),
        (
            16,
            vec![Event::TurnStarted {
                turn: turn.into(),
                by: TurnBy::User,
                quiet: false,
            }],
        ),
        (17, vec![accepted("req-123")]),
        (19, vec![item(true, "")]),
        (20, vec![append(&key, "Hel")]),
        (21, vec![append(&key, "lo")]),
        (22, vec![item(false, "Hello")]),
        (
            23,
            vec![
                Event::Context {
                    used: Some(1020),
                    size: Some(258_400),
                },
                Event::Tokens(TokenCount {
                    input: 1000,
                    output: 20,
                    cache_read: 100,
                    cache_write: 0,
                }),
            ],
        ),
        (
            27,
            vec![Event::TurnEnded {
                turn: turn.into(),
                end: TurnEnd::Completed,
            }],
        ),
    ];
    let mut events = replay.events;
    let listed = events.remove(&6).expect("line 6");
    let [Event::Models(models)] = &listed[..] else {
        panic!("{listed:?}");
    };
    assert_eq!(models.len(), 12);
    assert_eq!(models[0].value, "gpt-6.3-astra");
    assert!(models[0].is_default);
    assert_eq!(events, expected.into_iter().collect());
}

#[test]
fn a_second_turn_and_steering() {
    let replay = played("03-second-turn-and-steer");
    let turn = "01a2a2aa-b59a-7ce0-b1d7-b38b9de3bd56";
    assert!(matches!(
        replay.at(9),
        [Event::Refused { instruction, message }]
            if instruction == "line-8" && message == "no active turn to steer"
    ));
    assert!(matches!(replay.at(19), [Event::Refused { .. }]));
    assert_eq!(replay.at(24), [accepted("cm-2")]);
    assert_eq!(replay.at(28), [accepted("cm-steer")]);
    assert_eq!(
        replay.at(40),
        [
            Event::Closed {
                key: format!("{turn}/ms"),
                status: ItemStatus::Stopped,
            },
            Event::TurnEnded {
                turn: turn.into(),
                end: TurnEnd::Completed,
            },
        ]
    );
    let ends = replay
        .all()
        .filter(|event| matches!(event, Event::TurnEnded { .. }));
    assert_eq!(ends.count(), 1);
}

#[test]
fn a_retry_is_one_notice_and_a_retried_answer_starts_over() {
    let replay = played("03-end-states-retry");
    let notice = update(&replay.at(14)[0]);
    assert!(notice.open);
    assert_eq!(
        notice.body,
        ChatItemBody::Notice {
            level: NoticeLevel::Info,
            code: NoticeCode::Retrying,
            text: "Reconnecting... 1/1".into(),
        }
    );
    assert!(replay.at(16).is_empty());
    let turn = notice.turn.clone().expect("a turn");
    assert!(matches!(
        replay.at(18),
        [Event::Closed { key, .. }, Event::TurnEnded { .. }] if *key == format!("{turn}/retry")
    ));
    assert_eq!(failed(replay.at(18)), FailReason::Server);
    assert_eq!(failed(replay.at(28)), FailReason::Server);

    let first = update(&replay.at(35)[0]);
    assert_eq!(first.body, answer(""));
    assert_eq!(replay.at(36), [append(&first.key, "half ")]);
    let again = update(&replay.at(39)[0]);
    assert_eq!((&again.key, &again.body), (&first.key, &answer("")));
    assert_eq!(replay.at(40), [append(&first.key, "half ")]);
}

#[test]
fn reasoning_shows_the_summary_only() {
    let replay = played("03-plan-and-reasoning");
    let thinking = |text: &str| ChatItemBody::Thinking { text: text.into() };
    let first = update(&replay.at(14)[0]);
    assert_eq!((first.open, &first.body), (true, &thinking("")));
    assert_eq!(replay.at(16), [append(&first.key, "thinking")]);
    let done = update(&replay.at(17)[0]);
    assert_eq!((done.open, &done.body), (false, &thinking("thinking")));
    assert!(!format!("{:?}", replay.events).contains("RAW-PRIVATE"));
    assert!(!replay.saved.state.contains("RAW-PRIVATE"));
}

#[test]
fn a_question_of_the_default_model_is_part_of_its_answer() {
    let replay = played("03-code-mode-default-model");
    let ChatItemBody::Answer { questions, .. } = &update(&replay.at(72)[0]).body else {
        panic!("{:?}", replay.at(72));
    };
    let option = |value: &str| FieldOption {
        value: value.into(),
        label: value.into(),
        description: None,
    };
    assert_eq!(
        questions,
        &[ChatField {
            name: "q1".into(),
            label: "Red or blue?".into(),
            kind: FieldKind::One,
            options: vec![option("Red"), option("Blue")],
            other: true,
            ..ChatField::default()
        }]
    );
    assert!(matches!(
        replay.at(82),
        [
            ..,
            Event::TurnEnded {
                end: TurnEnd::Completed,
                ..
            }
        ]
    ));
    // The command of this trace asks; the question of the answer is no request.
    let asked = |body: &ChatItemBody| matches!(body, ChatItemBody::Request(r) if matches!(r.ask, ChatAsk::Question { .. }));
    assert!(!replay.items().any(asked));
}

#[test]
fn a_change_of_a_file_keeps_the_diff() {
    let replay = replay(
        "08-extra-checks",
        &Play {
            opening: Some(62),
            ..Play::default()
        },
    );
    let ChatItemBody::Files { files, status, .. } = &update(&replay.at(94)[0]).body else {
        panic!("{:?}", replay.at(94));
    };
    assert_eq!(files[0].change, ChatFileChange::Edit);
    assert_eq!(files[0].diff, "@@ -1 +1 @@\n-1\n+2\n");
    assert_eq!(*status, ItemStatus::Running);
}

#[test]
fn each_failure_is_told_apart() {
    let replay = played("03-end-states-noretry");
    let reasons: Vec<FailReason> = replay
        .all()
        .filter(|event| {
            matches!(
                event,
                Event::TurnEnded {
                    end: TurnEnd::Failed { .. },
                    ..
                }
            )
        })
        .map(|event| failed(std::slice::from_ref(event)))
        .collect();
    use FailReason::{ContextFull, Network, Other, Server, SignIn, UsageLimit};
    // 500, 429, usage limit, 401, 400, closed stream, context length, rate limit.
    assert_eq!(
        reasons,
        [
            Server,
            Server,
            UsageLimit,
            SignIn,
            Other,
            Other,
            ContextFull,
            Server
        ]
    );

    // Those the traces do not have.
    let table = [
        (json!("sessionBudgetExceeded"), UsageLimit),
        (json!("projectSpendLimitExceeded"), UsageLimit),
        (json!("unauthorized"), SignIn),
        (json!("serverOverloaded"), Server),
        (
            json!({"responseStreamDisconnected": {"httpStatusCode": null}}),
            Network,
        ),
        (
            json!({"httpConnectionFailed": {"httpStatusCode": null}}),
            Network,
        ),
        (
            json!({"responseStreamConnectionFailed": {"httpStatusCode": 503}}),
            Server,
        ),
        (
            json!({"responseTooManyFailedAttempts": {"httpStatusCode": null}}),
            Other,
        ),
        (
            json!({"activeTurnNotSteerable": {"turnKind": "compact"}}),
            Other,
        ),
        (Value::Null, Other),
    ];
    for (info, reason) in table {
        let mut drive = running();
        let step = drive.line(&notice(
            "turn/completed",
            json!({"turn": {"id": "u-1", "status": "failed",
                "error": {"message": "\u{1b}[1mboom", "codexErrorInfo": info}}}),
        ));
        assert_eq!(
            step.events,
            [Event::TurnEnded {
                turn: "u-1".into(),
                end: TurnEnd::Failed {
                    reason,
                    message: "boom".into(),
                },
            }],
            "{info}"
        );
    }
}

fn notice(method: &str, mut params: Value) -> Value {
    params["threadId"] = json!("t-1");
    json!({"method": method, "params": params})
}

fn item(method: &str, item: Value) -> Value {
    notice(method, json!({"turnId": "u-1", "item": item}))
}

fn instruct(id: &str, settings: ChosenSettings) -> Command {
    Command::Instruct {
        id: id.into(),
        content: hi(),
        settings,
        images: vec![],
    }
}

fn started(turn: &str) -> Value {
    notice("turn/started", json!({"turn": {"id": turn}}))
}

/// An open conversation with the turn `u-1` running.
fn running() -> Drive {
    let mut drive = Drive::opened(open_of("/w"));
    drive.command(instruct("i-1", ChosenSettings::default()));
    drive.line(&started("u-1"));
    drive
}

#[test]
fn a_late_end_of_the_earlier_turn_ends_nothing() {
    let completed = |turn: &str| {
        notice(
            "turn/completed",
            json!({"turn": {"id": turn, "status": "completed"}}),
        )
    };
    let mut drive = running();
    drive.line(&completed("u-1"));
    drive.command(instruct("i-2", ChosenSettings::default()));
    drive.line(&started("u-2"));
    assert!(drive.line(&completed("u-1")).events.is_empty());
    assert!(drive.line(&started("u-2")).events.is_empty());
    assert_eq!(drive.line(&completed("u-2")).events.len(), 1);
}

#[test]
fn a_turn_carries_only_the_settings_that_change() {
    let settings = |model: &str, effort: &str| ChosenSettings {
        model: Some(model.into()),
        effort: Some(effort.into()),
        permission: None,
    };
    let mut drive = Drive::opened(open_of("/w"));
    drive.command(instruct("i-1", settings("gpt-d", "medium")));
    let params = &drive.asked("turn/start")["params"];
    assert!(params.get("model").is_none() && params.get("effort").is_none());
    assert_eq!(params["threadId"], "t-1");
    assert_eq!(params["clientUserMessageId"], "i-1");
    assert_eq!(
        params["input"],
        json!([{"type": "text", "text": "hi", "text_elements": []}])
    );

    drive.reply("turn/start", json!({"turn": {"id": "u-0"}}));

    drive.command(instruct("i-2", settings("gpt-a", "medium")));
    let params = &drive.asked("turn/start")["params"];
    assert_eq!(params["model"], "gpt-a");
    assert!(params.get("effort").is_none());
    // Once the tool took it, it is what holds.
    let taken = drive.reply("turn/start", json!({"turn": {"id": "u-1"}}));
    assert!(taken.events.is_empty());
    drive.command(instruct("i-3", settings("gpt-a", "low")));
    let params = &drive.asked("turn/start")["params"];
    assert!(params.get("model").is_none());
    assert_eq!(params["effort"], "low");
}

#[test]
fn a_command_is_the_skill_of_that_name() {
    let mut drive = Drive::configured(open_of("/w"), json!([user_layer(json!({}))]));
    let skill = |name: &str, enabled: bool| {
        json!({"name": name, "description": "does \u{1b}[1mit", "path": format!("/s/{name}/SKILL.md"),
            "enabled": enabled})
    };
    let step = drive.reply(
        "skills/list",
        json!({"data": [{"cwd": "/w", "skills": [skill("on", true), skill("off", false)]}]}),
    );
    assert_eq!(
        step.events,
        [Event::Commands(vec![ChatCommand {
            name: "on".into(),
            description: "does it".into(),
        }])]
    );
    drive.answer(|_| {});
    drive.command(Command::Instruct {
        id: "i-1".into(),
        content: ChatContent::Command {
            name: "on".into(),
            args: "this file".into(),
        },
        settings: ChosenSettings::default(),
        images: vec![],
    });
    assert_eq!(
        drive.asked("turn/start")["params"]["input"],
        json!([
            {"type": "text", "text": "$on this file", "text_elements": []},
            {"type": "skill", "name": "on", "path": "/s/on/SKILL.md"},
        ])
    );
    drive.command(Command::Steer {
        id: "i-2".into(),
        turn: "u-1".into(),
        content: ChatContent::Command {
            name: "gone".into(),
            args: String::new(),
        },
    });
    let params = &drive.asked("turn/steer")["params"];
    assert_eq!(params["expectedTurnId"], "u-1");
    assert_eq!(
        params["input"],
        json!([{"type": "text", "text": "$gone", "text_elements": []}])
    );

    // The list is asked again when the files change.
    let asked = drive.sent.len();
    drive.line(&json!({"method": "skills/changed", "params": {}}));
    assert_eq!(drive.sent[asked]["method"], "skills/list");
}

#[test]
fn an_instruction_that_does_not_arrive_or_comes_too_late_is_returned() {
    let mut drive = Drive::opened(open_of("/w"));
    let step = drive.unconfirmed(Input::Do(instruct("i-1", ChosenSettings::default())));
    let back = drive.unconfirmed(Input::NotWritten(step.writes[0].id));
    let returned = |id: &str| Event::Returned {
        instruction: id.into(),
    };
    assert_eq!(back.events, [returned("i-1")]);
    assert!(back.writes.is_empty());

    let mut drive = Drive::opened(open_of("/w"));
    let step = drive.input(Input::Close);
    assert_eq!(step.process, Some(ProcessStep::CloseInput));
    let step = drive.command(instruct("i-2", ChosenSettings::default()));
    assert_eq!(step.events, [returned("i-2")]);
    assert!(step.writes.is_empty());
}

/// Every line any test makes the adapter write goes through `replay::written`, which checks it.
#[test]
fn writes_only_fields_the_schema_has() {
    for name in TRACES {
        played(name);
    }
    // The fields the traces never make it write.
    let layers = json!([user_layer(json!({"default_permissions": ":read-only",
        "approval_policy": {"granular": {"rules": true, "sandbox_approval": true,
            "mcp_elicitations": true}}}))]);
    let mut open = open_of("/w");
    open.conversation = Some(Conversation {
        id: "t-1".into(),
        used: true,
    });
    open.settings = ChosenSettings {
        model: Some("m".into()),
        effort: Some("low".into()),
        permission: None,
    };
    let mut drive = Drive::configured(open, layers);
    drive.answer(|result| result["sandbox"] = json!({"type": "readOnly"}));
    assert_eq!(drive.failure(), None);
    let change = ChosenSettings {
        model: Some("n".into()),
        effort: Some("high".into()),
        permission: None,
    };
    drive.command(instruct("i-1", change));
    drive.command(Command::Steer {
        id: "i-2".into(),
        turn: "u-1".into(),
        content: hi(),
    });
    let asked = &drive.asked("thread/resume")["params"];
    assert_eq!(asked["permissions"], ":read-only");
}

#[test]
fn a_turn_whose_end_never_came_ends_when_the_next_starts() {
    let mut drive = running();
    let events = drive.line(&started("u-2")).events;
    assert_eq!(
        events,
        [
            Event::TurnEnded {
                turn: "u-1".into(),
                end: TurnEnd::Interrupted,
            },
            Event::TurnStarted {
                turn: "u-2".into(),
                by: TurnBy::Tool,
                quiet: false,
            },
        ]
    );
}

#[test]
fn changed_skills_are_listed_again() {
    let replay = played("10-skills-and-mentions");
    let listed = replay.at(77).iter().any(|event| {
        matches!(event, Event::Commands(commands)
            if commands.iter().any(|command| command.name == "newskill"))
    });
    assert!(listed, "{:?}", replay.at(77));
}
