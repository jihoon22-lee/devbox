//! The recorded runs, line by line.

use super::{stored, tool_said};
use crate::adapter::rpc::Record;
use crate::adapter::rpc::replay::{Play, Replay, default_open, replay};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

/// The id of the runs that were recorded with one of our own.
const U: &str = "0f0e0d0c-1111-4222-8333-444455556666";

/// The events this task is about; later tasks add turns around them.
fn chosen(events: &[Event]) -> Vec<Event> {
    events
        .iter()
        .filter(|event| {
            matches!(
                event,
                Event::Opened { .. }
                    | Event::OpenFailed(_)
                    | Event::Reported(_)
                    | Event::SettingRefused { .. }
                    | Event::Models(_)
                    | Event::Commands(_)
                    | Event::Tokens(_)
                    | Event::Context { .. }
            )
        })
        .cloned()
        .collect()
}

fn run(name: &str, from: usize, change: impl FnOnce(&mut Open)) -> Replay {
    let mut open = default_open(Family::Omp, name, from);
    change(&mut open);
    let play = Play {
        from,
        open: Some(open),
        ..Play::default()
    };
    replay(Family::Omp, name, &play)
}

fn settings(model: &str, effort: &str, permission: Option<&str>) -> Event {
    Event::Reported(ReportedSettings {
        model: Some(model.into()),
        effort: Some(effort.into()),
        permission: permission.map(|value| ReportedPermission {
            value: (!value.is_empty()).then(|| value.into()),
            detail: value.into(),
        }),
    })
}

/// `Opened` and the settings told with it: the record and whether it is a new one.
fn opened(events: &[Event]) -> (Record, bool) {
    match events.first() {
        Some(Event::Opened {
            conversation,
            version: None,
            replaced,
        }) => (
            serde_json::from_str(conversation).expect("a record"),
            *replaced,
        ),
        other => panic!("{other:?}"),
    }
}

fn refusal(key: SettingKey, message: &str) -> Event {
    Event::SettingRefused {
        key,
        message: message.into(),
    }
}

fn names(events: &[Event]) -> Vec<String> {
    let [Event::Commands(told)] = &chosen(events)[..] else {
        panic!("{events:?}");
    };
    told.iter().map(|command| command.name.clone()).collect()
}

fn tokens(input: u64, output: u64, cache_read: u64) -> Event {
    Event::Tokens(TokenCount {
        input,
        output,
        cache_read,
        cache_write: 0,
    })
}

fn context(used: u64) -> Event {
    Event::Context {
        used: Some(used),
        size: Some(32000),
    }
}

fn model_run() {
    let replay = run("model", 1, |_| {});
    let efforts: Vec<String> = ["off", "auto", "minimal", "low", "medium", "high", "xhigh"]
        .map(Into::into)
        .into();
    let model = |name: &str, is_default| ChatModel {
        value: format!("mock/{name}"),
        label: name.into(),
        efforts: efforts.clone(),
        default_effort: None,
        is_default,
    };
    let bad = "이 모델에서 쓸 수 없는 추론 수준입니다: bogus";
    let expected = [
        (
            7,
            vec![Event::Models(vec![
                model("mock-a", true),
                model("mock-b", false),
            ])],
        ),
        (26, vec![settings("mock/mock-b", "medium", None)]),
        (28, vec![settings("mock/mock-b", "low", None)]),
        (
            47,
            vec![refusal(SettingKey::Model, "Model not found: mock/nope")],
        ),
        (
            49,
            vec![refusal(SettingKey::Model, "Model not found: nope/mock-a")],
        ),
        (52, vec![refusal(SettingKey::Effort, bad)]),
        (54, vec![settings("mock/mock-b", "off", None)]),
        (87, vec![settings("mock/mock-a", "off", None)]),
        (89, vec![settings("mock/mock-a", "high", None)]),
    ];
    // The first row is all there is of these events.
    let told: Vec<(usize, Vec<Event>)> = replay
        .events
        .iter()
        .map(|(line, events)| (*line, chosen(events)))
        .filter(|(line, events)| ![2, 6].contains(line) && !events.is_empty())
        .collect();
    assert_eq!(told, expected);
    opened(replay.at(2));
    assert_eq!(
        chosen(replay.at(2))[1..],
        [settings("mock/mock-a", "medium", Some(""))]
    );
    assert_eq!(
        names(replay.at(6)),
        [
            "jobs",
            "context",
            "autoresearch",
            "green",
            "review",
            "annotate",
            "init"
        ]
    );
}

#[test]
fn each_run_opens_as_recorded() {
    model_run();

    let auto = run("auto", 1, |_| {});
    opened(&chosen(auto.at(10)));
    assert_eq!(
        chosen(auto.at(10))[1],
        settings("mock/mock-a", "auto", Some(""))
    );
    assert_eq!(chosen(auto.at(31)), [settings("mock/mock-a", "low", None)]);
    assert_eq!(
        chosen(auto.at(35)),
        [refusal(
            SettingKey::Effort,
            "이 모델에서 쓸 수 없는 추론 수준입니다: bogus"
        )]
    );

    let new = run("named", 1, |_| {});
    assert_eq!(opened(new.at(7)).0.id, U);
    assert_eq!(
        chosen(new.at(7))[1],
        settings("mock/mock-a", "high", Some(""))
    );
    let gone = run("named", 11, |open| {
        stored(open, U, "/fixture/1/a/b/work", true);
    });
    assert_eq!(gone.at(12), [Event::OpenFailed(OpenFailure::Gone)]);
    let unused = run("named", 15, |open| {
        stored(open, U, "/fixture/1/a/b/work", false);
        open.fresh = U.into();
    });
    let (record, replaced) = opened(unused.at(21));
    assert!(record.id == U && replaced);
    let again = run("named", 50, |open| {
        stored(open, U, "/fixture/1/a/b/work", true);
        open.settings = ChosenSettings {
            model: Some("mock/mock-b".into()),
            effort: Some("low".into()),
            permission: Some("write".into()),
        };
    });
    assert_eq!(opened(again.at(56)).0.id, U);
    assert_eq!(
        chosen(again.at(56))[1],
        settings("mock/mock-b", "low", Some("write"))
    );

    let second = run("named_two", 21, |open| {
        let id = "0f0e0d0c-1111-4222-8333-444455556667";
        stored(open, id, "/fixture/1/a/b/work", true);
    });
    assert_eq!(
        chosen(second.at(29)),
        [Event::OpenFailed(OpenFailure::InUse)]
    );

    let nologin = run("nologin", 1, |_| {});
    assert_eq!(nologin.at(2), [Event::OpenFailed(OpenFailure::SignIn)]);
    let unknown = run("nomodel", 1, |open| {
        open.settings.model = Some("mock/nope".into())
    });
    let said = "Model \"mock/nope\" not found\n\nRun `omp models find <pattern>` to search, or `omp models` to list all.";
    assert_eq!(unknown.at(2), [Event::OpenFailed(tool_said(said))]);
    let short = run("nomodel", 5, |open| {
        open.settings.model = Some("mock-b".into())
    });
    opened(short.at(11));
    assert_eq!(
        chosen(short.at(11))[1],
        settings("mock/mock-b", "high", Some(""))
    );

    let begins = |replay: &Replay, line: usize, start: &str| match replay.at(line) {
        [Event::OpenFailed(OpenFailure::Tool { message })] => {
            assert!(message.starts_with(start), "{message}");
        }
        other => panic!("{other:?}"),
    };
    begins(
        &run("own_flags", 1, |_| {}),
        2,
        "Error: --session-id cannot be combined with ",
    );
    let unkept =
        "omp가 대화를 저장하지 않아 다시 열 수 없습니다. 프로필 명령에서 --no-session을 빼세요.";
    let flags = run("own_flags", 81, |_| {});
    assert_eq!(chosen(flags.at(86)), [Event::OpenFailed(tool_said(unkept))]);

    let restore = run("sess_restore", 43, |_| {});
    let said = "Could not restore model mock/mock-b";
    assert_eq!(restore.at(45), [Event::OpenFailed(tool_said(said))]);

    let asked = run("ext_start", 1, |_| {});
    opened(&chosen(asked.at(10)));
    let written: Vec<(usize, &Value)> = asked
        .writes
        .iter()
        .map(|(line, sent)| (*line, sent))
        .collect();
    let types: Vec<&Value> = written.iter().map(|(_, sent)| &sent["type"]).collect();
    assert_eq!(
        types,
        [
            "set_event_filter",
            "get_state",
            "extension_ui_response",
            "get_available_models",
            "get_session_stats",
            "prompt",
            "get_session_stats"
        ]
    );
    let cancel = json!({"type": "extension_ui_response", "id": "1600497df52d4eb6",
        "cancelled": true});
    assert_eq!(written[2], (3, &cancel));

    let started = run("start_run", 1, |_| {});
    assert_eq!(
        opened(&chosen(started.at(10))).0.id,
        "c1111111-2222-4333-8444-555555555555"
    );

    let commands = run("commands", 1, |_| {});
    let rest = [
        "late",
        "autoresearch",
        "green",
        "review",
        "annotate",
        "my-prompt",
        "init",
    ];
    let first = [
        "todo",
        "jobs",
        "usage",
        "changelog",
        "tools",
        "context",
        "dirs",
        "skill:first-skill",
    ];
    assert_eq!(names(commands.at(6)), [&first[..], &rest[..]].concat());
    let mut then = vec!["jobs", "context", "skill:first-skill", "skill:second-skill"];
    then.extend(["late", "added-later"]);
    then.extend(&rest[1..]);
    assert_eq!(names(commands.at(17)), then);

    let stats = run("stats", 1, |_| {});
    assert_eq!(chosen(stats.at(7)), [tokens(0, 0, 0), context(9731)]);
    assert_eq!(chosen(stats.at(24)), [tokens(1000, 40, 0), context(1000)]);
    assert_eq!(chosen(stats.at(57))[0], tokens(3000, 120, 0));
    let resumed = run("stats", 61, |open| {
        let id = "0f0e0d0c-1111-4222-8333-44445555bbbb";
        stored(open, id, "/fixture/1/a/b/work", true);
    });
    opened(&chosen(resumed.at(62)));
    assert_eq!(chosen(resumed.at(67))[0], tokens(3000, 120, 0));
    assert_eq!(chosen(resumed.at(84))[0], tokens(4000, 160, 0));
    let cache = run("cache", 1, |_| {});
    assert_eq!(chosen(cache.at(22))[0], tokens(1000, 40, 400));
}
