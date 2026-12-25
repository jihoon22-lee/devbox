//! What changes after `Opened`: a `Set` of each key, and what the tool changes by itself.

use super::open_tests::{Drive, ID, initialized, open_of, reported, settings};
use super::replay::{Play, replay};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

mod folder;
mod gap;

fn set(drive: &mut Drive, key: SettingKey, value: Option<&str>) -> Step {
    drive.command(Command::Set {
        key,
        value: value.map(str::to_owned),
    })
}

/// The requests written since `from`.
fn since(drive: &Drive, from: usize) -> Vec<Value> {
    drive.requests().split_off(from)
}

fn applied(model: &str, effort: Option<&str>) -> Value {
    let mut answer = settings();
    answer["applied"] = json!({"model": model, "effort": effort});
    answer
}

fn get() -> Value {
    json!({"subtype": "get_settings"})
}

fn model(value: &str) -> Value {
    json!({"subtype": "set_model", "model": value})
}

fn effort(value: Option<&str>) -> Value {
    json!({"subtype": "apply_flag_settings", "settings": {"effortLevel": value}})
}

fn asks() -> Value {
    json!({"subtype": "apply_flag_settings", "settings": {"useAutoModeDuringPlan": false}})
}

fn mode(value: &str) -> Value {
    json!({"subtype": "set_permission_mode", "mode": value})
}

fn model_and_effort(model: &str, effort: &str) -> Event {
    Event::Reported(ReportedSettings {
        model: Some(model.into()),
        effort: Some(effort.into()),
        permission: None,
    })
}

fn permission(value: &str) -> Event {
    Event::Reported(ReportedSettings {
        permission: Some(ReportedPermission {
            value: Some(value.into()),
            detail: value.into(),
        }),
        ..ReportedSettings::default()
    })
}

fn refused(key: SettingKey, message: &str) -> Event {
    Event::SettingRefused {
        key,
        message: message.into(),
    }
}

fn init(model: &str, mode: &str) -> Value {
    json!({"type": "system", "subtype": "init", "model": model, "permissionMode": mode,
        "session_id": ID})
}

#[test]
fn a_chosen_model_is_set_and_read_back() {
    let mut drive = Drive::opened(open_of("/w"));
    let from = drive.sent.len();
    set(&mut drive, SettingKey::Model, Some("sonnet"));
    assert_eq!(since(&drive, from), [model("sonnet")]);
    drive.reply("set_model", json!({"model": "claude-sonnet-5-6"}));
    assert_eq!(since(&drive, from), [model("sonnet"), get()]);
    let step = drive.reply("get_settings", applied("claude-sonnet-5-6", Some("high")));
    assert_eq!(step.events, [model_and_effort("sonnet", "high")]);

    // The tool went on with another model.
    set(&mut drive, SettingKey::Model, Some("opus"));
    drive.reply("set_model", json!({"model": "claude-opus-5-6"}));
    let step = drive.reply("get_settings", applied("claude-sonnet-5-6", None));
    let wanted = [
        model_and_effort("sonnet", ""),
        refused(SettingKey::Model, ""),
    ];
    assert_eq!(step.events, wanted);
}

#[test]
fn a_short_name_the_list_does_not_have_stays_the_name() {
    let mut drive = Drive::opened(open_of("/w"));
    set(&mut drive, SettingKey::Model, Some("best"));
    drive.reply("set_model", json!({"model": "claude-opus-5-6"}));
    let step = drive.reply("get_settings", applied("claude-opus-5-6", Some("medium")));
    assert_eq!(step.events, [model_and_effort("best", "medium")]);
    assert_eq!(
        drive.line(&init("claude-opus-5-6", "default")),
        Step::default()
    );
}

#[test]
fn the_tools_own_model_is_that_of_the_users_settings() {
    for (stored, sent, resolved) in [
        (Some("sonnet"), "sonnet", "claude-sonnet-5-6"),
        (None, "default", "claude-opus-5-6"),
    ] {
        // "default" is a word for the tool, not the name of a model.
        let name = if sent == "default" { "opus" } else { sent };
        let mut drive = Drive::opened(open_of("/w"));
        let from = drive.sent.len();
        set(&mut drive, SettingKey::Model, None);
        assert_eq!(since(&drive, from), [get()]);
        let mut answer = settings();
        answer["effective"] = json!({"model": stored});
        drive.reply("get_settings", answer);
        drive.reply("set_model", json!({"model": resolved}));
        assert_eq!(since(&drive, from), [get(), model(sent), get()]);
        let step = drive.reply("get_settings", applied(resolved, Some("medium")));
        assert_eq!(step.events, [model_and_effort(name, "medium")]);
    }
}

#[test]
fn a_chosen_effort_is_set_between_two_looks_at_the_settings() {
    for (now, told) in [(Some("low"), "low"), (Some("medium"), "medium"), (None, "")] {
        let mut drive = Drive::opened(open_of("/w"));
        let from = drive.sent.len();
        set(&mut drive, SettingKey::Effort, Some("low"));
        assert_eq!(since(&drive, from), [get()]);
        drive.reply("get_settings", settings());
        assert_eq!(since(&drive, from), [get(), effort(Some("low"))]);
        drive.reply("apply_flag_settings", json!({}));
        assert_eq!(since(&drive, from), [get(), effort(Some("low")), get()]);
        let step = drive.reply("get_settings", applied("claude-opus-5-6", now));
        let mut wanted = vec![model_and_effort("opus", told)];
        if now != Some("low") {
            let text = super::open::effort_text("low", now);
            wanted.push(refused(SettingKey::Effort, &text));
        }
        assert_eq!(step.events, wanted, "{now:?}");
    }

    let mut drive = Drive::opened(open_of("/w"));
    let from = drive.sent.len();
    set(&mut drive, SettingKey::Effort, None);
    drive.reply("get_settings", settings());
    drive.reply("apply_flag_settings", json!({}));
    assert_eq!(since(&drive, from), [get(), effort(None), get()]);
    let step = drive.reply("get_settings", applied("claude-opus-5-6", Some("high")));
    assert_eq!(step.events, [model_and_effort("opus", "high")]);
}

#[test]
fn a_chosen_permission_is_one_message() {
    for now in ["acceptEdits", "default"] {
        let mut drive = Drive::opened(open_of("/w"));
        let from = drive.sent.len();
        set(&mut drive, SettingKey::Permission, Some("acceptEdits"));
        assert_eq!(since(&drive, from), [mode("acceptEdits")]);
        let step = drive.reply("set_permission_mode", json!({"mode": now}));
        let mut wanted = vec![permission(now)];
        if now != "acceptEdits" {
            wanted.push(refused(SettingKey::Permission, ""));
        }
        assert_eq!(step.events, wanted);
    }
}

/// A conversation that did not say how plan mode is to ask, as the user had set it.
pub(super) fn opened_without_asking() -> Drive {
    let mut answer = settings();
    answer["sources"] =
        json!([{"source": "userSettings", "settings": {"useAutoModeDuringPlan": true}}]);
    let mut drive = Drive::new(open_of("/w"));
    drive.questions(initialized(), answer);
    assert!(drive.is_open());
    drive
}

#[test]
fn the_first_permission_of_a_process_that_did_not_ask_in_plan_mode_asks_first() {
    let mut drive = opened_without_asking();
    let from = drive.sent.len();
    set(&mut drive, SettingKey::Permission, Some("plan"));
    assert_eq!(since(&drive, from), [get()]);
    drive.reply("get_settings", settings());
    assert_eq!(since(&drive, from), [get(), asks()]);
    drive.reply("apply_flag_settings", json!({}));
    assert_eq!(since(&drive, from), [get(), asks(), mode("plan")]);
    let step = drive.reply("set_permission_mode", json!({"mode": "plan"}));
    assert_eq!(step.events, [permission("plan")]);

    let from = drive.sent.len();
    set(&mut drive, SettingKey::Permission, Some("default"));
    assert_eq!(since(&drive, from), [mode("default")]);
}

#[test]
fn no_permission_cannot_be_set_on_an_open_tool() {
    let mut drive = Drive::opened(open_of("/w"));
    let from = drive.sent.len();
    let step = set(&mut drive, SettingKey::Permission, None);
    assert_eq!(step.events, [refused(SettingKey::Permission, "")]);
    assert!(since(&drive, from).is_empty());
}

#[test]
fn an_error_ends_the_setting_with_the_tools_words() {
    use SettingKey::{Effort, Model, Permission};
    for (key, value, answered) in [
        (Model, Some("x"), &[][..]),
        (Model, None, &[]),
        (Model, Some("x"), &["set_model"]),
        (Effort, Some("low"), &[]),
        (Effort, Some("low"), &["get_settings"]),
        (
            Effort,
            Some("low"),
            &["get_settings", "apply_flag_settings"],
        ),
        (Permission, Some("plan"), &[]),
    ] {
        let mut drive = Drive::opened(open_of("/w"));
        set(&mut drive, key, value);
        for subtype in answered {
            let body = match *subtype {
                "get_settings" => settings(),
                "set_model" => json!({"model": "x"}),
                _ => json!({}),
            };
            drive.reply(subtype, body);
        }
        let asked = drive.sent.last().expect("a request")["request"]["subtype"].clone();
        let written = drive.sent.len();
        let step = drive.error(asked.as_str().expect("a subtype"), "no\u{7}");
        assert_eq!(step.events, [refused(key, "no")], "{key:?} {answered:?}");
        assert_eq!(drive.sent.len(), written, "{key:?} {answered:?}");
    }
}

#[test]
fn a_change_told_during_a_setting_that_is_refused_is_told_with_the_refusal() {
    let changed_model = Event::Reported(ReportedSettings {
        model: Some("sonnet".into()),
        ..ReportedSettings::default()
    });
    for how in ["error", "lost", "settings"] {
        let mut drive = opened_without_asking();
        let input = Input::Do(Command::Set {
            key: SettingKey::Permission,
            value: Some("acceptEdits".into()),
        });
        let step = drive.unconfirmed(input);
        // The value asked for: told first, it would end the `Set` before the refusal.
        assert_eq!(
            drive.line(&init("claude-opus-5-6", "acceptEdits")),
            Step::default()
        );
        let step = match how {
            "error" => drive.error("get_settings", "no"),
            "lost" => drive.input(Input::NotWritten(step.writes[0].id)),
            _ => {
                let mut answer = settings();
                answer["sources"] = json!([{"source": "projectSettings"}]);
                drive.reply("get_settings", answer)
            }
        };
        assert!(
            matches!(step.events[0], Event::SettingRefused { .. }),
            "{how}"
        );
        assert_eq!(step.events[1..], [permission("acceptEdits")], "{how}");
        let again = init("claude-opus-5-6", "acceptEdits");
        assert_eq!(drive.line(&again), Step::default(), "{how}");
    }

    let mut drive = Drive::opened(open_of("/w"));
    set(&mut drive, SettingKey::Model, Some("x"));
    drive.line(&init("claude-sonnet-5-6", "default"));
    let step = drive.error("set_model", "no");
    let wanted = [refused(SettingKey::Model, "no"), changed_model];
    assert_eq!(step.events, wanted);

    // Nor is it forgotten when the last answer names no model.
    let mut drive = Drive::opened(open_of("/w"));
    set(&mut drive, SettingKey::Model, Some("x"));
    drive.line(&init("claude-sonnet-5-6", "default"));
    drive.reply("set_model", json!({}));
    let step = drive.reply("get_settings", json!({"applied": {"effort": "low"}}));
    let effort = Event::Reported(ReportedSettings {
        effort: Some("low".into()),
        ..ReportedSettings::default()
    });
    let model = refused(SettingKey::Model, "");
    let sonnet = Event::Reported(ReportedSettings {
        model: Some("sonnet".into()),
        ..ReportedSettings::default()
    });
    assert_eq!(step.events, [effort, model, sonnet]);

    // A change the answer itself overtook is not told.
    let mut drive = Drive::opened(open_of("/w"));
    set(&mut drive, SettingKey::Permission, Some("acceptEdits"));
    drive.line(&init("claude-opus-5-6", "plan"));
    let step = drive.reply("set_permission_mode", json!({"mode": "acceptEdits"}));
    assert_eq!(step.events, [permission("acceptEdits")]);
}

#[test]
fn a_setting_changed_by_the_tool_is_told_once() {
    let mut drive = Drive::opened(open_of("/w"));
    let changed = drive.line(&init("claude-sonnet-5-6", "default"));
    let wanted = Event::Reported(ReportedSettings {
        model: Some("sonnet".into()),
        ..ReportedSettings::default()
    });
    assert_eq!(changed.events, [wanted]);
    assert_eq!(
        drive.line(&init("claude-sonnet-5-6", "default")),
        Step::default()
    );

    let status = json!({"type": "system", "subtype": "status", "permissionMode": "plan",
        "session_id": ID});
    assert_eq!(drive.line(&status).events, [permission("plan")]);
    assert_eq!(drive.line(&status), Step::default());
    let quiet = json!({"type": "system", "subtype": "status", "status": null});
    assert_eq!(drive.line(&quiet), Step::default());

    let commands = json!({"type": "system", "subtype": "commands_changed",
        "commands": [{"name": "new"}]});
    let told = Event::Commands(vec![ChatCommand {
        name: "new".into(),
        description: String::new(),
    }]);
    assert_eq!(drive.line(&commands).events, std::slice::from_ref(&told));
    assert_eq!(drive.line(&commands).events, [told]);
}

#[test]
fn what_the_tool_says_while_its_setting_is_being_changed_waits_for_the_answer() {
    let mut drive = Drive::opened(open_of("/w"));
    set(&mut drive, SettingKey::Permission, Some("acceptEdits"));
    let step = drive.line(&init("claude-opus-5-6", "acceptEdits"));
    assert_eq!(step, Step::default());
    let step = drive.reply("set_permission_mode", json!({"mode": "acceptEdits"}));
    assert_eq!(step.events, [permission("acceptEdits")]);
}

#[test]
fn a_passed_model_is_told_by_the_name_that_was_passed() {
    let (opus, sonnet) = ("claude-opus-5-6", "claude-sonnet-5-6");
    for (passed, resolved, now, told) in [
        // One of two short names for the same model.
        ("best", sonnet, sonnet, "best"),
        // The full name, which the list calls by a short one.
        (sonnet, sonnet, sonnet, sonnet),
        (sonnet, sonnet, opus, "opus"),
    ] {
        let mut open = open_of("/w");
        open.settings.model = Some(passed.into());
        let mut first = initialized();
        let models = first["models"].as_array_mut().expect("a list");
        models.push(json!({"value": "best", "resolvedModel": sonnet}));
        let mut drive = Drive::opened_with(open, first, applied(resolved, None));
        // The tool changes to another one and to this.
        drive.line(&init("another", "default"));
        let step = drive.line(&init(now, "default"));
        let wanted = Event::Reported(ReportedSettings {
            model: Some(told.into()),
            ..ReportedSettings::default()
        });
        assert_eq!(step.events, [wanted], "{passed} {now}");
    }
}

#[test]
fn a_setting_that_did_not_arrive_is_refused() {
    for second in [false, true] {
        let mut drive = Drive::opened(open_of("/w"));
        let input = Input::Do(Command::Set {
            key: SettingKey::Effort,
            value: Some("low".into()),
        });
        let mut step = drive.unconfirmed(input);
        if second {
            drive.input(Input::Wrote(step.writes[0].id));
            let id = drive.sent.last().expect("a request")["request_id"].clone();
            let answer = json!({"type": "control_response",
                "response": {"subtype": "success", "request_id": id, "response": settings()}});
            step = drive.unconfirmed(Input::Line {
                stream: Stream::Out,
                bytes: answer.to_string().as_bytes(),
            });
        }
        let lost = drive.input(Input::NotWritten(step.writes[0].id));
        assert_eq!(lost.events, [refused(SettingKey::Effort, "")], "{second}");
        assert!(lost.writes.is_empty());
        assert!(drive.adapter.save().state.contains("\"pending\":{}"));
        set(&mut drive, SettingKey::Permission, Some("plan"));
        let step = drive.reply("set_permission_mode", json!({"mode": "plan"}));
        assert_eq!(step.events, [permission("plan")]);
    }
}

#[test]
fn the_recorded_settings() {
    let play = Play::default();
    let told = replay("set_control", None, &play);
    let at_no_line: Vec<&Event> = told
        .at(0)
        .iter()
        .filter(|event| matches!(event, Event::Reported(said) if said.permission.is_none()))
        .collect();
    assert_eq!(
        at_no_line,
        [
            &model_and_effort("claude-sonnet-5-5", "medium"),
            &model_and_effort("claude-sonnet-5-5", "low"),
            &model_and_effort("no-such-model", "low"),
        ]
    );
    assert_eq!(told.at(16), [permission("acceptEdits")]);
    for (line, message) in [
        (
            32,
            "Cannot set permission mode to bypassPermissions because the session was not \
             launched with --dangerously-skip-permissions",
        ),
        (
            34,
            "Cannot set permission mode: must be one of acceptEdits, auto, bypassPermissions, \
             default, dontAsk, plan",
        ),
    ] {
        assert_eq!(told.at(line), [refused(SettingKey::Permission, message)]);
    }

    let own = replay("e49_tool_default", Some("plain"), &play);
    assert_eq!(own.at(5)[3], reported("sonnet", "medium", "default"));
    assert_eq!(own.at(10), [model_and_effort("haiku", "medium")]);
    assert_eq!(own.at(25), [model_and_effort("opus", "low")]);
    assert_eq!(own.at(30), [model_and_effort("opus", "medium")]);

    let together = replay("e49_together", None, &play);
    for line in [24, 28] {
        assert_eq!(together.at(line), [permission("acceptEdits")]);
    }

    let bypass = replay("e29_bypass", Some("mode"), &play);
    assert_eq!(bypass.at(28), [permission("default")]);

    let plan = replay("e69_plan_asks", None, &play);
    assert_eq!(plan.at(37), [permission("default")]);
    assert_eq!(plan.at(49), [permission("plan")]);

    let list = replay("cmd_list", None, &play);
    let [Event::Commands(commands)] = list.at(21) else {
        panic!("{:?}", list.at(21));
    };
    assert_eq!(commands.len(), 39);
    for name in ["later-skill", "later-cmd"] {
        assert!(
            commands.iter().any(|command| command.name == name),
            "{name}"
        );
    }
}
