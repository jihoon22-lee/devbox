//! Changing the settings of an open conversation.

use super::*;
use crate::adapter::FolderSettings;
use crate::adapter::acp::replay::{OPENCODE, Traced, replay};
use crate::model::SettingKey;

use SettingKey::{Effort, Model, Permission};

const ABSENT: &str = "지금 모델에서는 고를 수 없습니다.";
const UNKNOWN: &str = "이 도구는 기본값을 알려 주지 않습니다. 목록에서 고르세요.";
const NOT_USED: &str = "도구가 고른 값을 쓰지 않습니다.";

fn told(event: &Event) -> Option<String> {
    Some(match event {
        Event::Reported(reported) => {
            let value = reported
                .permission
                .as_ref()
                .and_then(|p| p.value.as_deref());
            format!(
                "Reported {} {} {}",
                reported.model.as_deref().unwrap_or("-"),
                reported.effort.as_deref().unwrap_or("-"),
                value.unwrap_or("-"),
            )
        }
        Event::SettingRefused { key, message } => format!("Refused {key:?} {message}"),
        Event::TurnEnded { .. } => "end".into(),
        _ => return None,
    })
}

#[test]
fn every_recorded_change_gives_its_events() {
    type Rows = &'static [(usize, &'static [&'static str])];
    let rows: [(&Traced, &str, Rows); 2] = [
        (
            &OPENCODE,
            "08-settings",
            &[
                (7, &["Reported mock/m1 high -"]),
                (14, &[]),
                (
                    20,
                    &["Refused Model Invalid params: model not found: mock/m1#high"],
                ),
                (
                    22,
                    &[
                        "Refused Model 도구가 고른 값을 쓰지 않습니다.",
                        "Reported mock/m1 high -",
                    ],
                ),
                (
                    37,
                    &["Refused Model Invalid params: model not found: mock/nope"],
                ),
                (
                    39,
                    &["Refused Effort Invalid params: effort not found: bogus"],
                ),
                (51, &["Reported mock/m1 low -"]),
            ],
        ),
        (
            &ANTIGRAVITY,
            "08-config",
            &[
                (12, &["Reported gemini-3.6-flash high default"]),
                (13, &[]),
                (16, &["Reported gemini-3.6-flash low default"]),
                (27, &["Reported gemini-3.1-pro high default"]),
                (33, &["Refused Model Unknown model ID: nope"]),
                (
                    35,
                    &[
                        "Refused Effort Thinking level \"max\" is not offered for model \"Gemini 3.1 Pro\"",
                    ],
                ),
                (37, &["Refused Permission "]),
                (39, &["Refused Permission Unknown mode: yolo"]),
                (46, &["Reported gemini-3.1-pro high default"]),
                (83, &["Reported gemini-3.1-pro high accept-edits"]),
                (118, &["Reported gemini-3.1-pro high plan"]),
                (165, &["Reported gemini-3.1-pro high accept-edits"]),
                (171, &["Reported gemini-3.6-flash high accept-edits"]),
            ],
        ),
    ];
    for (traced, name, rows) in rows {
        let replayed = replay(traced, name);
        let lines = traced.lines(name);
        for &(line, expected) in rows {
            let events = replayed.events.get(&line).into_iter().flatten();
            let actual: Vec<String> = events.filter_map(told).collect();
            let mut expected: Vec<String> = expected.iter().map(|&t| t.to_owned()).collect();
            // The words of the trace, whatever they are.
            if expected == ["Refused Permission "] {
                let said = lines[line - 1]["msg"]["error"]["message"].as_str();
                expected[0] += said.expect("an error");
            }
            assert_eq!(actual, expected, "{name}:{line}");
        }
    }
    let replayed = replay(&OPENCODE, "08-settings");
    let models = replayed.events[&14].iter().find_map(|event| match event {
        Event::Models(models) => models.iter().find(|model| model.value == "mock/m2"),
        _ => None,
    });
    assert_eq!(models.expect("models").efforts, ["low", "medium", "high"]);
    let mut made_up = replayed.events[&0].iter().filter_map(told);
    assert_eq!(
        made_up.next_back().as_deref(),
        Some("Reported mock/m2 high -")
    );
    // What still asks after the changes: the rights are the mode's, not read-only.
    let replayed_antigravity = replay(&ANTIGRAVITY, "08-config");
    let asks = |line: usize| {
        let mut events = replayed_antigravity.events.get(&line).into_iter().flatten();
        events.any(|event| {
            matches!(event, Event::Item(item)
                if matches!(item.body, ChatItemBody::Request(_)))
        })
    };
    assert!((89..=92).all(|line| !asks(line)));
    for line in [100, 111, 126, 137] {
        assert!(asks(line), "{line}");
    }
    let detail = |name, traced, line: usize| {
        let replayed = replay(traced, name);
        replayed.events[&line].iter().find_map(|event| match event {
            Event::Reported(reported) => reported.permission.clone().map(|p| p.detail),
            _ => None,
        })
    };
    assert_eq!(
        detail("08-settings", &OPENCODE, 51).as_deref(),
        Some("Plan")
    );
    assert_eq!(
        detail("08-config", &ANTIGRAVITY, 83).as_deref(),
        Some("Accept edits")
    );
}

fn change(talk: &mut Talk, key: SettingKey, value: Option<&str>) -> Step {
    talk.events.clear();
    talk.feed(Input::Do(Command::Set {
        key,
        value: value.map(str::to_owned),
    }))
}

/// The set options so far, then what the latest step told of the settings.
fn outcome(events: &[Event]) -> Vec<String> {
    events.iter().filter_map(told).collect()
}

fn all(model_now: &str, effort_now: &str) -> [Value; 3] {
    [model(model_now), effort(effort_now), mode("build")]
}

/// An open OpenCode conversation on `m1` with `low` and nothing chosen.
fn open() -> Talk {
    let mut talk = start(&OpenCode, choosing(None, None, None));
    talk.options(&all("m1", "low"));
    talk
}

/// Sets `value` and lets the tool take it.
fn take(talk: &mut Talk, key: SettingKey, value: &str, options: &[Value]) {
    change(talk, key, Some(value));
    talk.options(options);
}

#[test]
fn a_permission_of_the_start_is_not_replaced() {
    let mut talk = start(&OpenCode, choosing(None, None, Some("ask")));
    talk.options(&[model("m1"), mode("build")]);
    take(&mut talk, Permission, "plan", &[model("m1"), mode("plan")]);
    assert_eq!(outcome(&talk.events), ["Reported m1  ask"]);
}

#[test]
fn a_new_model_keeps_the_chosen_effort() {
    let mut talk = open();
    take(&mut talk, Effort, "high", &all("m1", "high"));
    change(&mut talk, Model, Some("m2"));
    talk.options(&all("m2", "low"));
    assert_eq!(outcome(&talk.events), [] as [&str; 0]);
    talk.options(&all("m2", "high"));
    assert_eq!(
        talk.set(),
        [("effort", "high"), ("model", "m2"), ("effort", "high")]
    );
    assert_eq!(outcome(&talk.events), ["Reported m2 high -"]);
}

#[test]
fn a_model_without_the_effort_says_so() {
    let lacks = "이 모델은 추론 수준 high을(를) 제공하지 않아 low(으)로 이어 갑니다.";
    let none = "이 모델은 추론 수준을 고를 수 없어 high 없이 이어 갑니다.";
    let low = option("effort", "thought_level", "low", &["low"]);
    for (options, text) in [(vec![model("m2"), low], lacks), (vec![model("m2")], none)] {
        let mut talk = open();
        take(&mut talk, Effort, "high", &all("m1", "high"));
        change(&mut talk, Model, Some("m2"));
        talk.options(&options);
        assert_eq!(talk.set().len(), 2);
        let after: Vec<&Event> = talk
            .events
            .iter()
            .skip_while(|event| !matches!(event, Event::Reported(_)))
            .collect();
        assert_eq!(after.len(), 2, "{:?}", talk.events);
        assert!(matches!(after[1], Event::Item(item)
            if matches!(&item.body, ChatItemBody::Notice { text: said, .. } if said == text)));
    }
}

#[test]
fn a_change_that_did_not_happen_is_refused() {
    let refused = |key: &str, text: &str| format!("Refused {key} {text}");
    let mut talk = start(&OpenCode, choosing(None, None, None));
    talk.options(&[model("m1")]);
    let step = change(&mut talk, Effort, Some("high"));
    assert_eq!(step.writes, []);
    assert_eq!(outcome(&step.events), [refused("Effort", ABSENT)]);
    // Reopened, OpenCode does not tell its own values.
    let resumed = Open {
        conversation: Some(Conversation {
            id: "n1".into(),
            used: true,
        }),
        ..Open::default()
    };
    let mut talk = start(&OpenCode, resumed);
    talk.options(&all("m1", "low"));
    let step = change(&mut talk, Model, None);
    assert_eq!(step.writes, []);
    assert_eq!(outcome(&step.events), [refused("Model", UNKNOWN)]);
    let mut talk = open();
    change(&mut talk, Model, Some("m2"));
    talk.refuse();
    assert_eq!(outcome(&talk.events), [refused("Model", "no")]);
    let mut talk = open();
    change(&mut talk, Model, Some("m2"));
    talk.options(&all("m1", "low"));
    assert_eq!(outcome(&talk.events), [refused("Model", NOT_USED)]);
    // Not written.
    let mut talk = open();
    talk.events.clear();
    let step = talk.give(Input::Do(Command::Set {
        key: Model,
        value: Some("m2".into()),
    }));
    let events = talk.give(Input::NotWritten(step.writes[0].id)).events;
    assert_eq!(outcome(&events), [refused("Model", "")]);
    // What follows the model and is not written is no refusal.
    let mut talk = open();
    take(&mut talk, Effort, "high", &all("m1", "high"));
    talk.events.clear();
    talk.give(Input::Do(Command::Set {
        key: Model,
        value: Some("m2".into()),
    }));
    let id = talk.request()["id"].clone();
    let reply = json!({"id": id, "result": {"configOptions": all("m2", "low")}});
    let step = talk.give(Input::Line {
        stream: Stream::Out,
        bytes: reply.to_string().as_bytes(),
    });
    let again = talk.give(Input::NotWritten(step.writes[0].id));
    let last = talk.give(Input::NotWritten(again.writes[0].id));
    assert_eq!(outcome(&last.events), ["Reported m2 low -"]);
}

#[test]
fn only_a_confirmed_value_is_chosen() {
    let mut talk = open();
    take(&mut talk, Effort, "high", &all("m1", "high"));
    change(&mut talk, Effort, Some("low"));
    talk.refuse();
    take(&mut talk, Model, "m2", &all("m2", "low"));
    assert_eq!(talk.set().last(), Some(&("effort", "high")));
}

#[test]
fn back_to_the_tools_own_value() {
    let efforts = |now| option("effort", "thought_level", now, &["low", "high", "default"]);
    let mut talk = start(&OpenCode, choosing(Some("m2"), None, None));
    talk.options(&[model("m1"), efforts("low")]);
    talk.options(&[model("m2"), efforts("low")]);
    change(&mut talk, Effort, None);
    assert_eq!(talk.set().last(), Some(&("effort", "default")));
    talk.options(&[model("m2"), efforts("default")]);
    assert_eq!(outcome(&talk.events), ["Reported m2 default -"]);
    change(&mut talk, Model, None);
    assert_eq!(talk.set().last(), Some(&("model", "m1")));
    talk.options(&[model("m1"), efforts("default")]);
    assert_eq!(outcome(&talk.events), ["Reported m1 default -"]);
}

#[test]
fn the_same_value_is_not_written() {
    let mut talk = open();
    for (key, value) in [(Model, "m1"), (Effort, "low"), (Permission, "build")] {
        let step = change(&mut talk, key, Some(value));
        assert_eq!(step.writes, []);
        assert_eq!(outcome(&step.events), ["Reported m1 low -"]);
    }
}

/// The mode may have been changed in a line that nobody saw.
#[test]
fn after_a_line_that_was_not_read_the_same_value_is_written() {
    let listed = [model("m1"), effort("low"), mode("default")];
    let gaps: [fn(&mut Talk); 2] = [
        |talk| drop(talk.feed(Input::Lost)),
        |talk| drop(talk.raw(b"plain text")),
    ];
    for gap in gaps {
        let mut talk = start(&Antigravity, choosing(None, None, None));
        talk.options(&listed);
        gap(&mut talk);
        let again = |talk: &mut Talk| change(talk, Permission, Some("default")).writes.len();
        // Neither an error nor a reply without a list says what the tool is set to.
        assert_eq!(again(&mut talk), 1);
        talk.refuse();
        assert_eq!(outcome(&talk.events), ["Refused Permission no"]);
        assert_eq!(again(&mut talk), 1);
        talk.reply(json!({}));
        let refused = format!("Refused Permission {NOT_USED}");
        assert_eq!(outcome(&talk.events), [refused]);
        assert_eq!(again(&mut talk), 1);
        talk.options(&listed);
        assert_eq!(outcome(&talk.events), ["Reported m1 low default"]);
        // The list of the reply is known again.
        assert_eq!(again(&mut talk), 0);
    }
}

#[test]
fn a_set_whose_reply_may_be_lost_is_sent_once_more() {
    let sent = |step: &Step| -> Vec<Value> {
        let lines = step.writes.iter();
        lines
            .map(|write| serde_json::from_slice(&write.bytes).expect("JSON"))
            .collect()
    };
    let mut talk = open();
    let first = sent(&change(&mut talk, Model, Some("m2"))).remove(0);
    // Only a line that may have been the reply.
    assert_eq!(talk.raw(b"plain text").writes, []);
    let step = talk.feed(Input::Lost);
    let [again] = sent(&step).try_into().expect("one line");
    assert_eq!(again["params"], first["params"]);
    assert_eq!(again["method"], first["method"]);
    assert_ne!(again["id"], first["id"]);
    assert_eq!(outcome(&step.events), [""; 0]);
    assert_eq!(talk.feed(Input::Lost).writes, []);
    // One of the two replies counts.
    let late = json!({"id": first["id"], "result": {"configOptions": all("m2", "low")}});
    assert_eq!(talk.line(&late), Step::default());
    talk.options(&all("m2", "low"));
    assert_eq!(outcome(&talk.events), ["Reported m2 low -"]);
    assert_eq!(talk.feed(Input::Lost).writes, []);

    // The effort that follows a model, too; and nothing after `Close`.
    let mut talk = open();
    take(&mut talk, Effort, "high", &all("m1", "high"));
    take(&mut talk, Model, "m2", &all("m2", "low"));
    let step = talk.feed(Input::Lost);
    assert_eq!(sent(&step)[0]["params"]["value"], "high");
    talk.options(&all("m2", "high"));
    assert_eq!(outcome(&talk.events), ["Reported m2 high -"]);
    change(&mut talk, Model, Some("m1"));
    talk.give(Input::Close);
    assert_eq!(talk.feed(Input::Lost).writes, []);
}

#[test]
fn what_the_tool_changes_is_told_once() {
    let changed = |talk: &mut Talk, options: &[Value]| {
        let update = json!({
            "sessionUpdate": "config_option_update",
            "configOptions": options,
        });
        outcome(&super::super::turn_tests::update(talk, update))
    };
    let mut talk = open();
    assert_eq!(changed(&mut talk, &all("m1", "low")), [] as [&str; 0]);
    assert_eq!(changed(&mut talk, &all("m2", "low")), ["Reported m2 low -"]);
    assert_eq!(changed(&mut talk, &all("m2", "low")), [] as [&str; 0]);
    // While ours is under way it is told once, at the end.
    change(&mut talk, Effort, Some("high"));
    assert_eq!(changed(&mut talk, &all("m1", "high")), [] as [&str; 0]);
    talk.events.clear();
    talk.options(&all("m1", "high"));
    assert_eq!(outcome(&talk.events), ["Reported m1 high -"]);
    let mut talk = start(&OpenCode, choosing(None, None, Some("ask")));
    talk.options(&[model("m1"), mode("build")]);
    talk.events.clear();
    let update = json!({"sessionUpdate": "current_mode_update", "currentModeId": "yolo"});
    let events = super::super::turn_tests::update(&mut talk, update);
    let permission = events.iter().find_map(|event| match event {
        Event::Reported(reported) => reported.permission.clone(),
        _ => None,
    });
    let detail = ReportedPermission {
        value: None,
        detail: "YOLO".into(),
    };
    assert_eq!(permission, Some(detail));
}

#[test]
fn a_locked_permission_is_not_set_and_says_why() {
    const BY_COMMAND: &str = "프로필의 명령에 적힌 대로 묻지 않고 실행합니다.";
    const BY_FOLDER: &str = "이 폴더의 훅이 승인을 대신할 수 있어 권한을 고를 수 없습니다.";
    let used = |file: &str| Open {
        trust: FolderSettings::Use,
        shown: vec![file.into()],
        ..choosing(None, None, None)
    };
    let mut talk = start(&Antigravity, used("/work/.agents/hooks.json"));
    talk.options(&[model("m1"), mode("default")]);
    let step = change(&mut talk, Permission, Some("plan"));
    assert_eq!(step.writes, []);
    let said = format!("Refused Permission {BY_FOLDER}");
    assert_eq!(outcome(&step.events), [said]);
    // Servers approve nothing.
    let mut talk = start(&Antigravity, used("/work/.agents/mcp_config.json"));
    talk.options(&[model("m1"), mode("default")]);
    assert_eq!(change(&mut talk, Permission, Some("plan")).writes.len(), 1);
    let mut talk = start(&Antigravity, choosing(None, None, Some(SKIP)));
    talk.options(&[model("m1"), mode("default")]);
    let skips = permission(None, "묻지 않고 실행");
    for value in [None, Some("default"), Some("plan")] {
        let step = change(&mut talk, Permission, value);
        assert_eq!(step.writes, []);
        let said = format!("Refused Permission {BY_COMMAND}");
        assert_eq!(outcome(&step.events), [said]);
    }
    let update = json!({
        "sessionUpdate": "config_option_update",
        "configOptions": [model("m2"), mode("default")],
    });
    let events = super::super::turn_tests::update(&mut talk, update);
    let reported = events.iter().find_map(|event| match event {
        Event::Reported(reported) => reported.permission.clone(),
        _ => None,
    });
    assert_eq!(reported, skips);
}

#[test]
fn a_model_that_left_before_its_effort_came_is_refused() {
    let mut talk = open();
    take(&mut talk, Effort, "high", &all("m1", "high"));
    change(&mut talk, Model, Some("m2"));
    talk.options(&all("m2", "low"));
    talk.options(&all("m1", "high"));
    let refused = format!("Refused Model {NOT_USED}");
    assert_eq!(outcome(&talk.events), [&refused, "Reported m1 high -"]);
    // The `Set` is over.
    change(&mut talk, Effort, Some("low"));
    talk.options(&all("m1", "low"));
    assert_eq!(outcome(&talk.events), ["Reported m1 low -"]);
}

#[test]
fn a_list_held_back_is_told_when_the_set_fails() {
    let values = ["m1", "m2", "m3"];
    let longer = [option("model", "model", "m1", &values), effort("low")];
    for written in [true, false] {
        let mut talk = open();
        talk.events.clear();
        let step = talk.give(Input::Do(Command::Set {
            key: Effort,
            value: Some("high".into()),
        }));
        let update = json!({
            "sessionUpdate": "config_option_update",
            "configOptions": longer,
        });
        let events = super::super::turn_tests::update(&mut talk, update);
        assert!(!events.iter().any(|e| matches!(e, Event::Models(_))));
        talk.events.clear();
        if written {
            talk.refuse();
        } else {
            talk.feed(Input::NotWritten(step.writes[0].id));
        }
        assert_eq!(talk.models().map(Vec::len), Some(3), "{written}");
    }
}

/// The reply to the latest request, without the `Wrote` of what it makes the adapter write.
fn give_options(talk: &mut Talk, options: &[Value]) -> Step {
    let id = talk.request()["id"].clone();
    let reply = json!({"id": id, "result": {"configOptions": options}});
    talk.give(Input::Line {
        stream: Stream::Out,
        bytes: reply.to_string().as_bytes(),
    })
}

#[test]
fn a_set_that_was_answered_did_arrive() {
    let set = |key, value: &str| {
        Input::Do(Command::Set {
            key,
            value: Some(value.into()),
        })
    };
    let mut talk = open();
    let step = talk.give(set(Effort, "high"));
    give_options(&mut talk, &all("m1", "high"));
    let late = talk.give(Input::NotWritten(step.writes[0].id));
    assert_eq!((late.events, late.writes), (vec![], vec![]));
    // With the effort that follows a model on its way, and after its reply.
    let first = talk.give(set(Model, "m2"));
    let follow = give_options(&mut talk, &all("m2", "low"));
    let late = talk.give(Input::NotWritten(first.writes[0].id));
    assert_eq!((late.events, late.writes), (vec![], vec![]));
    let done = give_options(&mut talk, &all("m2", "high"));
    assert_eq!(outcome(&done.events), ["Reported m2 high -"]);
    let late = talk.give(Input::NotWritten(follow.writes[0].id));
    assert_eq!((late.events, late.writes), (vec![], vec![]));
}
