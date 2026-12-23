//! The settings and rights that go with an instruction.

use super::super::open_tests::{Drive, open_of, user_layer};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

fn chosen(model: Option<&str>, effort: Option<&str>, permission: Option<&str>) -> ChosenSettings {
    ChosenSettings {
        model: model.map(Into::into),
        effort: effort.map(Into::into),
        permission: permission.map(Into::into),
    }
}

fn instruct(drive: &mut Drive, id: &str, settings: ChosenSettings) -> Step {
    drive.command(Command::Instruct {
        id: id.into(),
        content: ChatContent::Text { text: "hi".into() },
        settings,
    })
}

fn turn_params(drive: &Drive) -> &Value {
    &drive.asked("turn/start")["params"]
}

const RIGHTS: [&str; 4] = [
    "approvalPolicy",
    "approvalsReviewer",
    "sandboxPolicy",
    "permissions",
];

fn rights_sent(drive: &Drive) -> Vec<&str> {
    let params = turn_params(drive);
    RIGHTS
        .into_iter()
        .filter(|key| params.get(key).is_some())
        .collect()
}

fn opened_with(permission: &str, layers: Value) -> Drive {
    let mut open = open_of("/w");
    open.settings = chosen(None, None, Some(permission));
    let mut drive = Drive::configured(open, layers);
    drive.answer(|_| {});
    drive
}

fn said(sandbox: Value, approval: &str, model: &str, effort: Value) -> Value {
    json!({"method": "thread/settings/updated", "params": {"threadId": "t-1", "threadSettings": {
        "approvalPolicy": approval, "approvalsReviewer": "user", "sandboxPolicy": sandbox,
        "activePermissionProfile": null, "model": model, "effort": effort,
    }}})
}

#[test]
fn the_rights_of_an_instruction_go_with_it() {
    let narrow = chosen(None, None, Some("read-only"));
    let mut drive = opened_with("full", json!([]));
    instruct(&mut drive, "i-1", narrow.clone());
    let params = turn_params(&drive);
    assert_eq!(params["approvalPolicy"], "on-request");
    assert_eq!(params["approvalsReviewer"], "user");
    assert_eq!(
        params["sandboxPolicy"],
        json!({"type": "readOnly", "networkAccess": false})
    );

    // Refused: what holds stays.
    drive.error("turn/start", "no");
    instruct(&mut drive, "i-2", narrow.clone());
    assert_eq!(rights_sent(&drive).len(), 3);
    drive.reply("turn/start", json!({"turn": {"id": "u-1"}}));
    instruct(&mut drive, "i-3", narrow.clone());
    assert!(rights_sent(&drive).is_empty());

    // Codex says otherwise.
    let full = json!({"type": "dangerFullAccess"});
    drive.line(&said(full, "never", "gpt-d", json!("medium")));
    instruct(&mut drive, "i-4", narrow);
    assert_eq!(rights_sent(&drive).len(), 3);

    let mut drive = opened_with("read-only", json!([]));
    instruct(&mut drive, "i-1", chosen(None, None, Some("read-only")));
    assert!(rights_sent(&drive).is_empty());
}

#[test]
fn what_codex_said_is_not_undone_by_the_reply() {
    let mut drive = opened_with("full", json!([]));
    instruct(&mut drive, "i-1", chosen(None, None, Some("read-only")));
    // Codex did not do as asked.
    let full = json!({"type": "dangerFullAccess"});
    let step = drive.line(&said(full, "never", "gpt-a", Value::Null));
    assert_eq!(
        step.events,
        [Event::Reported(ReportedSettings {
            model: Some("gpt-a".into()),
            effort: Some("high".into()),
            permission: Some(ReportedPermission {
                value: Some("full".into()),
                detail: "never · dangerFullAccess".into(),
            }),
        })]
    );
    drive.reply("turn/start", json!({"turn": {"id": "u-1"}}));
    instruct(&mut drive, "i-2", chosen(None, None, Some("read-only")));
    assert_eq!(rights_sent(&drive).len(), 3);
}

#[test]
fn a_permission_that_cannot_be_asked_for_refuses_the_instruction() {
    let profile = user_layer(json!({"default_permissions": ":read-only"}));
    let defines = json!({"name": {"type": "later"}, "config": {"permissions": {"mine": {}}}});
    for (layers, permission) in [
        (json!([]), Some("everything")),
        (json!([profile, defines]), None),
    ] {
        let mut drive = opened_with("full", layers);
        let before = drive.sent.len();
        let step = instruct(&mut drive, "i-1", chosen(None, None, permission));
        assert!(
            matches!(&step.events[..], [Event::Refused { instruction, message }]
                if instruction == "i-1" && !message.is_empty()),
            "{step:?}"
        );
        assert_eq!(drive.sent.len(), before);
    }
}

#[test]
fn the_users_profile_is_named_and_a_chosen_level_says_so() {
    let layers = json!([user_layer(json!({"default_permissions": ":read-only"}))]);
    let mut drive = opened_with("full", layers);
    instruct(&mut drive, "i-1", chosen(None, None, None));
    assert_eq!(turn_params(&drive)["permissions"], ":read-only");
    assert!(turn_params(&drive).get("sandboxPolicy").is_none());
    drive.reply("turn/start", json!({"turn": {"id": "u-1"}}));
    let step = instruct(&mut drive, "i-2", chosen(None, None, Some("workspace")));
    assert_eq!(
        turn_params(&drive)["sandboxPolicy"],
        json!({"type": "workspaceWrite", "writableRoots": [], "networkAccess": false,
            "excludeTmpdirEnvVar": false, "excludeSlashTmp": false})
    );
    assert!(
        step.events
            .iter()
            .any(|event| matches!(event, Event::Item(item)
            if item.key == "permission-profile")),
        "{step:?}"
    );
}

#[test]
fn the_tools_own_value_comes_back() {
    let mut drive = Drive::opened(open_of("/w"));
    instruct(
        &mut drive,
        "i-1",
        chosen(Some("gpt-a"), Some("xhigh"), None),
    );
    drive.reply("turn/start", json!({"turn": {"id": "u-1"}}));
    // No reasoning chosen: the default of the model this instruction uses.
    instruct(&mut drive, "i-2", chosen(Some("gpt-d"), None, None));
    assert_eq!(turn_params(&drive)["model"], "gpt-d");
    assert_eq!(turn_params(&drive)["effort"], "medium");
    drive.reply("turn/start", json!({"turn": {"id": "u-2"}}));
    instruct(&mut drive, "i-3", chosen(Some("gpt-a"), None, None));
    drive.reply("turn/start", json!({"turn": {"id": "u-3"}}));
    // No model chosen: the default model.
    instruct(&mut drive, "i-4", chosen(None, None, None));
    assert_eq!(turn_params(&drive)["model"], "gpt-d");
    assert_eq!(turn_params(&drive)["effort"], "medium");
}

/// `read-only` as an instruction has to say it in full.
fn says_read_only(drive: &Drive) {
    let params = turn_params(drive);
    assert_eq!(rights_sent(drive).len(), 3, "{params}");
    assert_eq!(params["approvalPolicy"], "on-request");
    assert_eq!(params["sandboxPolicy"]["type"], "readOnly");
}

#[test]
fn rights_that_codex_may_not_hold_are_sent_again() {
    let narrow = chosen(None, None, Some("read-only"));
    let full = chosen(None, None, Some("full"));

    // Wider rights are still on their way.
    let mut drive = opened_with("read-only", json!([]));
    instruct(&mut drive, "i-1", full.clone());
    instruct(&mut drive, "i-2", narrow.clone());
    says_read_only(&drive);

    // Their reply said nothing that can be read.
    for result in [Value::Null, json!({"other": 1})] {
        let mut drive = opened_with("read-only", json!([]));
        instruct(&mut drive, "i-1", full.clone());
        let id = drive.asked("turn/start")["id"].clone();
        drive.line(&json!({"id": id, "result": result}));
        instruct(&mut drive, "i-2", narrow.clone());
        says_read_only(&drive);
    }

    // Lines are missing.
    let mut drive = opened_with("read-only", json!([]));
    drive.input(Input::Lost);
    instruct(&mut drive, "i-1", narrow.clone());
    says_read_only(&drive);

    // The turn that carried other rights was still unanswered when they went missing.
    let mut drive = opened_with("read-only", json!([]));
    instruct(&mut drive, "i-1", full);
    drive.input(Input::Lost);
    drive.reply("turn/start", json!({"turn": {"id": "u-1"}}));
    instruct(&mut drive, "i-2", narrow.clone());
    says_read_only(&drive);

    // What Codex says holds cannot be read.
    let mut drive = opened_with("read-only", json!([]));
    drive.line(&json!({"method": "thread/settings/updated",
        "params": {"threadId": "t-1", "threadSettings": {"approvalPolicy": 1}}}));
    instruct(&mut drive, "i-1", narrow);
    says_read_only(&drive);
}

/// `read-only` and `full` are unanswered and Codex has said that the first holds.
fn two_unanswered() -> (Drive, [Value; 2]) {
    let mut drive = opened_with("full", json!([]));
    let ids = ["read-only", "full"].map(|permission| {
        instruct(&mut drive, permission, chosen(None, None, Some(permission)));
        drive.asked("turn/start")["id"].clone()
    });
    let narrow = json!({"type": "readOnly", "networkAccess": false});
    drive.line(&said(narrow, "on-request", "gpt-d", json!("medium")));
    (drive, ids)
}

#[test]
fn nothing_is_trusted_while_a_turn_is_unanswered() {
    let narrow = chosen(None, None, Some("read-only"));
    let (mut drive, _) = two_unanswered();
    instruct(&mut drive, "i-3", narrow.clone());
    says_read_only(&drive);
    assert_eq!(turn_params(&drive)["model"], "gpt-d");
    assert_eq!(turn_params(&drive)["effort"], "medium");

    // Both are answered, and what the second changed was not said yet.
    let (mut drive, ids) = two_unanswered();
    for (at, id) in ids.iter().enumerate() {
        let turn = json!({"turn": {"id": format!("u-{at}")}});
        drive.line(&json!({"id": id, "result": turn}));
    }
    instruct(&mut drive, "i-3", narrow);
    says_read_only(&drive);
}

#[test]
fn a_reply_that_says_nothing_drops_the_model_and_reasoning_too() {
    for result in [Value::Null, json!({"other": 1})] {
        let mut drive = Drive::opened(open_of("/w"));
        instruct(&mut drive, "i-1", chosen(Some("gpt-a"), None, None));
        let id = drive.asked("turn/start")["id"].clone();
        drive.line(&json!({"id": id, "result": result}));
        instruct(&mut drive, "i-2", chosen(None, None, None));
        assert_eq!(turn_params(&drive)["model"], "gpt-d", "{result}");
        assert_eq!(turn_params(&drive)["effort"], "medium", "{result}");
        assert_eq!(rights_sent(&drive).len(), 3, "{result}");
    }
}
