//! What has to hold when `Opened` is said: rights, model, effort and the folder's settings.

use super::super::open::effort_text;
use super::{Drive, initialized, open_of, reported, settings};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::path::PathBuf;

fn mode(value: &str) -> Value {
    json!({"subtype": "set_permission_mode", "mode": value})
}

fn answering(mode: Option<&str>) -> Value {
    let mut answer = initialized();
    answer["current_permission_mode"] = json!(mode);
    answer
}

/// An opening with the tool in `told`, with every question of the second step answered.
fn asked(chosen: Option<&str>, told: Option<&str>, settings: Value) -> Drive {
    let mut open = open_of("/w");
    open.settings.permission = chosen.map(str::to_owned);
    let mut drive = Drive::new(open);
    drive.questions(answering(told), settings);
    if chosen.is_some() {
        drive.reply("apply_flag_settings", json!({}));
    }
    drive
}

/// The requests after the three questions, without the one about plan mode.
fn then_set(drive: &Drive) -> Vec<Value> {
    let after = drive.requests().into_iter().skip(3);
    after
        .filter(|r| r["subtype"] != "apply_flag_settings")
        .collect()
}

fn mode_of(drive: &Drive) -> Option<&str> {
    let permission = drive.reported().permission.as_ref()?;
    permission.value.as_deref()
}

#[test]
fn a_profile_that_allows_everything_is_held_to_the_chosen_mode() {
    for told in [Some("bypassPermissions"), Some("auto"), None] {
        for answer in [Ok("default"), Ok("bypassPermissions"), Err("no")] {
            let mut drive = asked(Some("default"), told, settings());
            assert_eq!(then_set(&drive), [mode("default")], "{told:?}");
            assert!(!drive.is_open());
            match answer {
                Ok(answer) => drive.reply("set_permission_mode", json!({"mode": answer})),
                Err(error) => drive.error("set_permission_mode", error),
            };
            if answer == Ok("default") {
                assert!(drive.is_open(), "{told:?}");
                assert_eq!(mode_of(&drive), Some("default"));
            } else {
                assert_eq!(drive.failure(), Some(&OpenFailure::OtherSettings));
            }
        }
    }

    // A narrower mode of the tool stays, and a plan is entered from "default".
    for chosen in ["plan", "default", "acceptEdits", "bypassPermissions"] {
        let mut drive = asked(Some(chosen), Some("plan"), settings());
        assert_eq!(
            then_set(&drive),
            [mode("default"), mode("plan")],
            "{chosen}"
        );
        drive.reply("set_permission_mode", json!({"mode": "default"}));
        assert!(!drive.is_open());
        drive.reply("set_permission_mode", json!({"mode": "plan"}));
        assert_eq!(mode_of(&drive), Some("plan"), "{chosen}");
    }

    // A plan that is approved goes back to the mode from before it.
    for first in [Some("default"), Some("bypassPermissions"), None] {
        for second in [Some("plan"), Some("bypassPermissions"), None] {
            let mut drive = asked(Some("plan"), Some("bypassPermissions"), settings());
            assert_eq!(then_set(&drive), [mode("default"), mode("plan")]);
            for answer in [first, second] {
                if drive.failure().is_some() {
                    break;
                }
                match answer {
                    Some(answer) => drive.reply("set_permission_mode", json!({"mode": answer})),
                    None => drive.error("set_permission_mode", "no"),
                };
            }
            if (first, second) == (Some("default"), Some("plan")) {
                assert_eq!(mode_of(&drive), Some("plan"));
            } else {
                assert_eq!(drive.failure(), Some(&OpenFailure::OtherSettings));
                assert!(!drive.is_open());
            }
        }
    }
}

/// The settings with the given `defaultMode` of the folder and of the user.
fn modes_of(folder: Option<&str>, user: Option<&str>) -> Value {
    let mut answer = settings();
    let source = |name: &str, mode: &str| json!({"source": name, "settings": {"permissions": {"defaultMode": mode}}});
    let mut sources = Vec::new();
    sources.extend(user.map(|mode| source("userSettings", mode)));
    sources.extend(folder.map(|mode| source("projectSettings", mode)));
    answer["sources"] = json!(sources);
    answer
}

#[test]
fn rights_that_nobody_chose_are_narrowed() {
    type Row = (
        &'static str,
        Option<&'static str>,
        Option<&'static str>,
        &'static [&'static str],
    );
    let rows: [Row; 13] = [
        ("acceptEdits", Some("acceptEdits"), None, &["default"]),
        ("dontAsk", Some("dontAsk"), None, &["default"]),
        (
            "acceptEdits",
            Some("acceptEdits"),
            Some("bypassPermissions"),
            &["default"],
        ),
        ("auto", None, None, &["default"]),
        (
            "acceptEdits",
            Some("acceptEdits"),
            Some("plan"),
            &["default", "plan"],
        ),
        // The tool restored the plan: approving it must not return to a wider mode.
        ("plan", Some("plan"), None, &["default", "plan"]),
        ("auto", None, Some("bypassPermissions"), &["default"]),
        (
            "dontAsk",
            Some("dontAsk"),
            Some("bypassPermissions"),
            &["default"],
        ),
        ("default", Some("default"), Some("acceptEdits"), &[]),
        ("acceptEdits", Some("acceptEdits"), Some("acceptEdits"), &[]),
        ("acceptEdits", None, None, &[]),
        ("auto", None, Some("auto"), &[]),
        ("bypassPermissions", Some("bypassPermissions"), None, &[]),
    ];
    let bypass: Row = ("bypassPermissions", None, None, &[]);
    for (told, folder, user, set) in rows.into_iter().chain([bypass]) {
        let row = format!("{told} {folder:?} {user:?}");
        let mut open = open_of("/w");
        open.trust = FolderSettings::Use;
        open.shown = vec![PathBuf::from("/w/.claude/settings.json")];
        let mut drive = Drive::new(open);
        drive.questions(answering(Some(told)), modes_of(folder, user));
        let wanted: Vec<Value> = set.iter().map(|value| mode(value)).collect();
        assert_eq!(then_set(&drive), wanted, "{row}");
        if drive
            .requests()
            .iter()
            .any(|r| r["subtype"] == "apply_flag_settings")
        {
            drive.reply("apply_flag_settings", json!({}));
        }
        for value in set {
            drive.reply("set_permission_mode", json!({"mode": value}));
        }
        let now = set.last().copied().unwrap_or(told);
        let permission = drive.reported().permission.as_ref().expect("a permission");
        assert_eq!(permission.detail, now, "{row}");
        let choice = ["plan", "default", "acceptEdits", "bypassPermissions"].contains(&now);
        assert_eq!(permission.value.as_deref(), choice.then_some(now), "{row}");
    }

    // The command names it, and the user was told that a conversation does not use that.
    for (told, user, set) in [
        ("auto", Some("auto"), &["default"][..]),
        ("auto", Some("acceptEdits"), &["acceptEdits"]),
        ("auto", None, &["default"]),
        ("acceptEdits", Some("acceptEdits"), &[]),
        ("bypassPermissions", Some("auto"), &[]),
    ] {
        let mut open = open_of("/w");
        open.ignored = vec!["--permission-mode auto".into()];
        let mut drive = Drive::new(open);
        drive.questions(answering(Some(told)), modes_of(None, user));
        let wanted: Vec<Value> = set.iter().map(|value| mode(value)).collect();
        assert_eq!(then_set(&drive), wanted, "{told} {user:?}");
    }

    let mut drive = asked(None, None, settings());
    assert_eq!(then_set(&drive), Vec::<Value>::new());
    drive.reply("apply_flag_settings", json!({}));
    let permission = drive.reported().permission.clone().expect("a permission");
    assert_eq!(permission, ReportedPermission::default());
}

#[test]
fn a_conversation_the_tool_reopens_in_plan_mode_returns_to_asking() {
    for (folder, user) in [
        (Some("acceptEdits"), None),
        (None, Some("acceptEdits")),
        (None, Some("bypassPermissions")),
        (None, None),
    ] {
        let mut open = open_of("/w");
        open.conversation = Some(Conversation {
            id: super::ID.into(),
            used: true,
        });
        open.trust = FolderSettings::Use;
        open.shown = vec![PathBuf::from("/w/.claude/settings.json")];
        let mut drive = Drive::new(open);
        drive.questions(answering(Some("plan")), modes_of(folder, user));
        assert_eq!(then_set(&drive), [mode("default"), mode("plan")]);
    }
}

#[test]
fn a_chosen_plan_the_tool_is_already_in_is_entered_from_default() {
    let mut open = open_of("/w");
    open.conversation = Some(Conversation {
        id: super::ID.into(),
        used: true,
    });
    open.settings.permission = Some("plan".into());
    open.trust = FolderSettings::Use;
    open.shown = vec![PathBuf::from("/w/.claude/settings.json")];
    let mut drive = Drive::new(open);
    drive.questions(answering(Some("plan")), modes_of(Some("acceptEdits"), None));
    drive.reply("apply_flag_settings", json!({}));
    assert_eq!(then_set(&drive), [mode("default"), mode("plan")]);
}

#[test]
fn a_local_settings_file_narrows_like_the_project_one() {
    let mut answer = settings();
    answer["sources"] = json!([{"source": "localSettings",
        "settings": {"permissions": {"defaultMode": "acceptEdits"}}}]);
    let mut open = open_of("/w");
    open.trust = FolderSettings::Use;
    open.shown = vec![PathBuf::from("/w/.claude/settings.local.json")];
    let mut drive = Drive::new(open);
    drive.questions(answering(Some("acceptEdits")), answer);
    assert_eq!(then_set(&drive), [mode("default")]);
}

#[test]
fn the_users_own_mode_is_that_of_the_strongest_of_their_settings() {
    let source = |name: &str, mode: &str| json!({"source": name, "settings": {"permissions": {"defaultMode": mode}}});
    let mut answer = settings();
    answer["sources"] = json!([
        source("userSettings", "acceptEdits"),
        source("policySettings", "plan"),
        source("flagSettings", "default"),
    ]);
    let drive = asked(None, Some("auto"), answer);
    assert_eq!(then_set(&drive), [mode("default"), mode("plan")]);
}

#[test]
fn a_chosen_model_holds_when_the_conversation_opens() {
    let set = |model: &str| json!({"subtype": "set_model", "model": model});
    for model in ["opus", "claude-opus-5-6"] {
        let mut open = open_of("/w");
        open.settings.model = Some(model.into());
        let drive = Drive::opened(open);
        assert_eq!(then_set(&drive), Vec::<Value>::new(), "{model}");
        assert_eq!(drive.reported().model.as_deref(), Some(model));
    }

    let asking = |open: Open| {
        let mut drive = Drive::new(open);
        drive.questions(initialized(), settings());
        drive
    };
    let mut open = open_of("/w");
    open.settings.model = Some("best".into());
    let mut drive = asking(open.clone());
    assert_eq!(then_set(&drive), [set("best")]);
    drive.reply("apply_flag_settings", json!({}));
    assert!(!drive.is_open());
    drive.reply("set_model", json!({"model": "claude-opus-5-6"}));
    assert_eq!(drive.reported().model.as_deref(), Some("best"));

    open.settings.model = Some("haiku".into());
    let mut drive = asking(open);
    drive.reply("apply_flag_settings", json!({}));
    drive.error("set_model", "Model haiku is not allowed");
    assert_eq!(drive.failure(), Some(&OpenFailure::OtherSettings));

    for used in [false, true] {
        let mut open = open_of("/w");
        open.conversation = Some(Conversation {
            id: super::ID.into(),
            used,
        });
        open.reported.model = Some("best".into());
        let drive = asking(open);
        let wanted = if used { vec![set("best")] } else { Vec::new() };
        assert_eq!(then_set(&drive), wanted, "{used}");
    }

    let mut open = open_of("/w");
    open.settings.model = Some("best".into());
    open.settings.permission = Some("default".into());
    let mut drive = Drive::new(open);
    drive.questions(answering(Some("bypassPermissions")), settings());
    drive.reply("apply_flag_settings", json!({}));
    assert_eq!(then_set(&drive), [set("best"), mode("default")]);
    drive.reply("set_model", json!({"model": "claude-opus-5-6"}));
    assert!(!drive.is_open());
    drive.reply("set_permission_mode", json!({"mode": "default"}));
    assert!(drive.is_open());
}

#[test]
fn an_effort_that_does_not_hold_is_told() {
    for now in [Some("low"), None, Some("high")] {
        let mut open = open_of("/w");
        open.settings.effort = Some("high".into());
        let mut answer = settings();
        answer["applied"]["effort"] = json!(now);
        let drive = Drive::opened_with(open, initialized(), answer);
        let after = &drive.events[3..];
        assert_eq!(after[0], reported("opus", now.unwrap_or(""), "default"));
        if now == Some("high") {
            assert_eq!(after[1..], [Event::Work(Some(Vec::new()))]);
            continue;
        }
        let notice = Event::Item(ItemUpdate {
            key: "g1/n1".into(),
            turn: None,
            open: false,
            body: ChatItemBody::Notice {
                level: NoticeLevel::Info,
                code: NoticeCode::Tool,
                text: effort_text("high", now),
            },
        });
        assert_eq!(after[1..], [notice, Event::Work(Some(Vec::new()))]);
    }
}

#[test]
fn a_settings_file_the_user_did_not_see_stops_the_opening() {
    use FolderSettings::{NotAsked, Use, Without};
    const PROJECT: &str = "/w/.claude/settings.json";
    const LOCAL: &str = "/r/.claude/settings.local.json";
    type Row = (
        FolderSettings,
        &'static [&'static str],
        &'static [&'static str],
        &'static [&'static str],
    );
    const BOTH: &[&str] = &["projectSettings", "localSettings"];
    const P: &[&str] = &["projectSettings"];
    const L: &[&str] = &["localSettings"];
    let rows: [Row; 12] = [
        (NotAsked, &[], P, &[PROJECT]),
        (Use, &[PROJECT, LOCAL], BOTH, &[]),
        (Use, &[PROJECT], BOTH, &["/w/.claude/settings.local.json"]),
        (Without, &[PROJECT], P, &[PROJECT]),
        (NotAsked, &[], &["userSettings", "flagSettings"], &[]),
        // A link or an unclear `.git` file is listed in place of the file behind it.
        (Use, &["/w/.claude"], BOTH, &[]),
        (Use, &["/r/.claude"], L, &[]),
        (Use, &["/r/.claude"], P, &[PROJECT]),
        (Use, &["/r/.git"], L, &[]),
        (Use, &["/r/.git"], P, &[PROJECT]),
        (
            Use,
            &["/r/x.git", "/r/.claude/other.json"],
            L,
            &["/w/.claude/settings.local.json"],
        ),
        (
            Without,
            &["/w/.claude"],
            L,
            &["/w/.claude/settings.local.json"],
        ),
    ];
    for (trust, shown, read, unseen) in rows {
        let row = format!("{trust:?} {shown:?} {read:?}");
        let mut open = open_of("/w");
        open.trust = trust;
        open.shown = shown.iter().map(PathBuf::from).collect();
        let mut answer = settings();
        let sources: Vec<Value> = read.iter().map(|name| json!({"source": name})).collect();
        answer["sources"] = json!(sources);
        let mut drive = Drive::new(open);
        drive.questions(initialized(), answer);
        if unseen.is_empty() {
            drive.reply("apply_flag_settings", json!({}));
            assert!(drive.is_open(), "{row}");
            continue;
        }
        let files = unseen.iter().map(PathBuf::from).collect();
        assert_eq!(
            drive.failure(),
            Some(&OpenFailure::FolderFiles { files }),
            "{row}"
        );
        assert_eq!(drive.sent.len(), 3, "{row}");
    }

    let mut answer = settings();
    answer.as_object_mut().expect("an object").remove("sources");
    Drive::opened_with(open_of("/w"), initialized(), answer);
}

#[test]
fn plan_mode_asks_before_commands() {
    let asks = json!({"subtype": "apply_flag_settings",
        "settings": {"useAutoModeDuringPlan": false}});
    let written = |drive: &Drive| {
        let requests = drive.requests();
        requests.iter().filter(|r| **r == asks).count()
    };
    let with = |name: &str, value: Value| {
        let mut answer = settings();
        answer["sources"] = json!([{"source": name, "settings": {"useAutoModeDuringPlan": value}}]);
        answer
    };
    let choices = ["plan", "default", "acceptEdits", "bypassPermissions"];
    for chosen in choices.map(Some).into_iter().chain([None]) {
        let told = chosen.unwrap_or("default");
        let drive = asked(chosen, Some(told), settings());
        assert_eq!(written(&drive), 1, "{chosen:?}");
    }
    for value in [true, false] {
        for name in ["userSettings", "flagSettings", "policySettings"] {
            let drive = asked(None, Some("default"), with(name, json!(value)));
            assert_eq!(written(&drive), 0, "{name}");
            assert!(drive.is_open());
            let drive = asked(Some("default"), Some("default"), with(name, json!(value)));
            assert_eq!(written(&drive), 1, "{name}");
        }
    }
    let mut open = open_of("/w");
    open.trust = FolderSettings::Use;
    open.shown = vec![PathBuf::from("/w/.claude/settings.json")];
    let mut drive = Drive::new(open);
    drive.questions(initialized(), with("projectSettings", json!(false)));
    assert_eq!(written(&drive), 1);

    let mut drive = asked(None, Some("default"), settings());
    drive.error("apply_flag_settings", "no");
    let message = "no".into();
    assert_eq!(drive.failure(), Some(&OpenFailure::Tool { message }));
}
