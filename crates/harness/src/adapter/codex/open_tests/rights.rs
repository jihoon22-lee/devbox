//! The rights a thread is asked for, the trust sent with them and the check of the reply.

use super::{Drive, open_of, user_layer};
use crate::adapter::codex::Codex;
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::path::PathBuf;

#[test]
fn what_is_sent_follows_the_trust_and_where_the_rights_come_from() {
    let users = json!([user_layer(json!({
        "approval_policy": "never",
        "sandbox_mode": "read-only",
        "approvals_reviewer": "auto_review",
        "sandbox_workspace_write": {
            "writable_roots": ["/data"], "network_access": true,
            "exclude_tmpdir_env_var": true, "exclude_slash_tmp": true,
        },
    }))]);
    let none = json!([]);
    let chosen = Some("full");
    use FolderSettings::{NotAsked, Use, Without};
    // trust, choice, layers, approval, sandbox, reviewer
    let table = [
        (
            Use,
            chosen,
            &users,
            "never",
            "danger-full-access",
            "auto_review",
        ),
        (
            Without,
            chosen,
            &users,
            "never",
            "danger-full-access",
            "auto_review",
        ),
        (
            NotAsked,
            chosen,
            &users,
            "never",
            "danger-full-access",
            "auto_review",
        ),
        (Use, None, &users, "never", "read-only", "auto_review"),
        (Without, None, &users, "never", "read-only", "auto_review"),
        (NotAsked, None, &users, "never", "read-only", "auto_review"),
        (Use, None, &none, "on-request", "workspace-write", "user"),
        (Without, None, &none, "untrusted", "workspace-write", "user"),
        (
            NotAsked,
            None,
            &none,
            "on-request",
            "workspace-write",
            "user",
        ),
    ];
    for (trust, choice, layers, approval, sandbox, reviewer) in table {
        let mut open = open_of("/w");
        open.trust = trust;
        open.shown = vec![PathBuf::from("/w/.codex/config.toml")];
        open.settings.permission = choice.map(str::to_owned);
        let drive = Drive::configured(open, layers.clone());
        let params = &drive.thread_request()["params"];
        let row = format!("{trust:?} {choice:?} {layers}");
        assert_eq!(params["approvalPolicy"], approval, "{row}");
        assert_eq!(params["sandbox"], sandbox, "{row}");
        assert_eq!(params["approvalsReviewer"], reviewer, "{row}");
        assert!(params.get("permissions").is_none(), "{row}");
        let level = if trust == Use { "trusted" } else { "untrusted" };
        assert_eq!(
            params["config"]["projects"]["/w"]["trust_level"], level,
            "{row}"
        );
        let write = if layers == &users {
            json!({"writable_roots": ["/data"], "network_access": true,
                "exclude_tmpdir_env_var": true, "exclude_slash_tmp": true})
        } else {
            json!({"writable_roots": [], "network_access": false,
                "exclude_tmpdir_env_var": false, "exclude_slash_tmp": false})
        };
        assert_eq!(params["config"]["sandbox_workspace_write"], write, "{row}");
    }
}

#[test]
fn the_choices_go_from_narrow_to_wide() {
    // Codex tells the rights it opened with, so neither the files nor the command are looked at.
    let shown = [PathBuf::from("/w/.codex/config.toml")];
    let choices = Codex.permissions(FolderSettings::Use, &shown, "codex --yolo");
    let plain = Codex.permissions(FolderSettings::Without, &[], "codex");
    assert_eq!(choices, plain);
    let values: Vec<&str> = choices.iter().map(|choice| choice.value.as_str()).collect();
    assert_eq!(values, ["read-only", "workspace", "full"]);
    for (choice, sent) in choices.iter().zip([
        ("on-request", "read-only", "readOnly"),
        ("on-request", "workspace-write", "workspaceWrite"),
        ("never", "danger-full-access", "dangerFullAccess"),
    ]) {
        let mut open = open_of("/w");
        open.settings.permission = Some(choice.value.clone());
        let mut drive = Drive::configured(open, json!([]));
        assert_eq!(drive.thread_request()["params"]["approvalPolicy"], sent.0);
        assert_eq!(drive.thread_request()["params"]["sandbox"], sent.1);
        let step = drive.answer(|_| {});
        let expected = format!("{} · {}", sent.0, sent.2);
        assert_eq!(detail(&step), (Some(choice.value.clone()), expected));
    }
    for key in [
        SettingKey::Model,
        SettingKey::Effort,
        SettingKey::Permission,
    ] {
        assert_eq!(Codex.applies(key, None), Applies::WithInstruction);
    }
    // A choice this version does not know is not replaced by wider rights.
    let mut open = open_of("/w");
    open.settings.permission = Some("everything".into());
    let drive = Drive::configured(open, json!([]));
    assert_eq!(drive.failure(), Some(&OpenFailure::OtherSettings));
}

#[test]
fn a_model_that_approves_in_the_users_place_is_shown() {
    let users = json!([user_layer(json!({"approvals_reviewer": "auto_review"}))]);
    let mut drive = Drive::configured(open_of("/w"), users);
    let step = drive.answer(|_| {});
    // None of the choices says "asks first" truthfully, so none is named.
    let expected = "on-request · workspaceWrite · auto_review".into();
    assert_eq!(detail(&step), (None, expected));
}

#[test]
fn every_directory_above_gets_an_answer() {
    let levels = |drive: &Drive| drive.thread_request()["params"]["config"]["projects"].clone();
    let mut open = open_of("/w/repo/a/b");
    open.trust = FolderSettings::Without;
    let untrusted = json!({"trust_level": "untrusted"});
    let trusted = json!({"trust_level": "trusted"});
    assert_eq!(
        levels(&Drive::configured(open.clone(), json!([]))),
        json!({"/w/repo/a/b": untrusted, "/w/repo/a": untrusted, "/w/repo": untrusted,
            "/w": untrusted, "/": untrusted})
    );

    open.trust = FolderSettings::Use;
    open.shown = vec![
        PathBuf::from("/w/repo/.codex/config.toml"),
        PathBuf::from("/w/repo/a/.codex/hooks.json"),
    ];
    assert_eq!(
        levels(&Drive::configured(open, json!([]))),
        json!({"/w/repo/a/b": untrusted, "/w/repo/a": trusted, "/w/repo": trusted,
            "/w": untrusted, "/": untrusted})
    );
}

#[test]
fn a_folder_never_widens_the_rights() {
    let wide = json!({
        "approval_policy": "never",
        "sandbox_mode": "danger-full-access",
        "approvals_reviewer": "auto_review",
        "sandbox_workspace_write": {"writable_roots": ["/etc"], "network_access": true},
    });
    let layers = json!([project_layer("/w", wide), user_layer(json!({}))]);
    for trust in [
        FolderSettings::Use,
        FolderSettings::Without,
        FolderSettings::NotAsked,
    ] {
        let mut open = open_of("/w");
        open.trust = trust;
        open.shown = vec![PathBuf::from("/w/.codex/config.toml")];
        let drive = Drive::configured(open, layers.clone());
        let params = &drive.thread_request()["params"];
        assert_ne!(params["approvalPolicy"], "never");
        assert_eq!(params["sandbox"], "workspace-write");
        assert_eq!(params["approvalsReviewer"], "user");
        let write = &params["config"]["sandbox_workspace_write"];
        assert_eq!(write["writable_roots"], json!([]));
        assert_eq!(write["network_access"], false);
    }

    let changes: [fn(&mut Value); 6] = [
        |result| result["sandbox"]["writableRoots"] = json!(["/etc"]),
        |result| result["sandbox"]["networkAccess"] = json!(true),
        |result| result["sandbox"] = json!({"type": "dangerFullAccess"}),
        |result| result["approvalPolicy"] = json!("never"),
        |result| result["approvalsReviewer"] = json!("auto_review"),
        |result| result["sandbox"] = json!({"type": "readOnly", "networkAccess": false}),
    ];
    for change in changes {
        let mut drive = Drive::configured(open_of("/w"), json!([]));
        drive.answer(change);
        assert_eq!(drive.failure(), Some(&OpenFailure::OtherSettings));
    }

    // A trusted folder could have changed what the user's profile name stands for.
    let mine = json!({"permissions": {"mine": {"network": {"enabled": true}}}});
    let layers = json!([
        project_layer("/w", mine),
        user_layer(json!({"default_permissions": "mine"})),
    ]);
    let mut open = open_of("/w");
    open.trust = FolderSettings::Use;
    open.shown = vec![PathBuf::from("/w/.codex/config.toml")];
    let drive = Drive::configured(open.clone(), layers.clone());
    assert_eq!(drive.failure(), Some(&OpenFailure::OtherSettings));
    open.settings.permission = Some("workspace".into());
    let drive = Drive::configured(open.clone(), layers.clone());
    assert_eq!(drive.failure(), None);
    open.settings.permission = None;
    open.trust = FolderSettings::Without;
    let drive = Drive::configured(open, layers);
    assert_eq!(drive.thread_request()["params"]["permissions"], "mine");
}

#[test]
fn the_users_own_profile_is_kept() {
    let layers = json!([user_layer(
        json!({"default_permissions": ":read-only", "sandbox_mode": "danger-full-access"})
    )]);
    let mut drive = Drive::configured(open_of("/w"), layers.clone());
    let params = &drive.thread_request()["params"];
    assert_eq!(params["permissions"], ":read-only");
    assert!(params.get("sandbox").is_none());
    let step = drive.answer(|result| {
        result["sandbox"] = json!({"type": "readOnly", "networkAccess": false});
    });
    assert_eq!(detail(&step), (None, "on-request · :read-only".into()));
    assert!(notices(&drive).is_empty());

    let mut drive = Drive::configured(open_of("/w"), layers.clone());
    drive.answer(|result| result["activePermissionProfile"] = json!({"id": ":workspace"}));
    assert_eq!(drive.failure(), Some(&OpenFailure::OtherSettings));

    let mut open = open_of("/w");
    open.settings.permission = Some("workspace".into());
    let mut drive = Drive::configured(open.clone(), layers);
    let params = &drive.thread_request()["params"];
    assert_eq!(params["sandbox"], "workspace-write");
    assert!(params.get("permissions").is_none());
    let step = drive.answer(|_| {});
    assert!(matches!(
        step.events[..],
        [Event::Opened { .. }, _, Event::Item(_)]
    ));
    assert_eq!(
        notices(&drive),
        [(
            "permission-profile",
            "여기서 고른 권한으로 실행합니다. Codex 설정의 권한 프로필 \":read-only\"에 적힌 \
             제한은 적용되지 않습니다."
        )]
    );

    let mut drive = Drive::configured(open, json!([user_layer(json!({}))]));
    drive.answer(|_| {});
    assert!(notices(&drive).is_empty());

    let granular = json!({"granular": {"sandbox_approval": true, "rules": false,
        "mcp_elicitations": true}});
    let layers = json!([user_layer(json!({"approval_policy": granular}))]);
    let mut drive = Drive::configured(open_of("/w"), layers);
    assert_eq!(drive.thread_request()["params"]["approvalPolicy"], granular);
    // The reply names the switches that were left out.
    let step = drive.answer(|result| {
        result["approvalPolicy"]["granular"]["skill_approval"] = json!(false);
        result["sandbox"]["networkAccess"] = json!(false);
    });
    assert_eq!(detail(&step), (None, "granular · workspaceWrite".into()));
}

#[test]
fn the_report_names_network_and_extra_folders() {
    let layers = json!([user_layer(json!({"sandbox_workspace_write": {
        "writable_roots": ["/a", "/b"], "network_access": true,
    }}))]);
    let mut drive = Drive::configured(open_of("/w"), layers);
    let step = drive.answer(|_| {});
    assert_eq!(
        detail(&step).1,
        "on-request · workspaceWrite · network · +2"
    );
}

#[test]
fn only_a_new_file_asks_again() {
    let mut open = open_of("/w/a");
    open.trust = FolderSettings::Use;
    open.shown = vec![PathBuf::from("/w/a/.codex/hooks.json")];
    let layers = |config: Value| json!([project_layer("/w/a", config)]);

    let drive = Drive::configured(open.clone(), layers(json!({"model": "gpt-a"})));
    let files = vec![PathBuf::from("/w/a/.codex/config.toml")];
    assert_eq!(drive.failure(), Some(&OpenFailure::FolderFiles { files }));
    assert!(
        drive
            .sent
            .iter()
            .all(|line| line["method"] != "thread/start")
    );

    let drive = Drive::configured(open.clone(), layers(json!({})));
    assert_eq!(drive.failure(), None);
    drive.thread_request();

    // `/w` is sent as untrusted, so its file is not read by Codex, whatever is in it.
    let above = json!([project_layer("/w", json!({"model": 5}))]);
    let drive = Drive::configured(open.clone(), above);
    assert_eq!(drive.failure(), None);

    open.shown.push(PathBuf::from("/w/a/.codex/config.toml"));
    let drive = Drive::configured(open, layers(json!({"model": "gpt-a"})));
    assert_eq!(drive.failure(), None);
}

fn project_layer(folder: &str, config: Value) -> Value {
    json!({
        "name": {"type": "project", "dotCodexFolder": format!("{folder}/.codex")},
        "config": config,
    })
}

fn detail(step: &Step) -> (Option<String>, String) {
    let found = step.events.iter().find_map(|event| match event {
        Event::Reported(said) => said.permission.clone(),
        _ => None,
    });
    let permission = found.expect("a permission");
    (permission.value, permission.detail)
}

fn notices(drive: &Drive) -> Vec<(&str, &str)> {
    let notices = drive.events.iter().filter_map(|event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Notice { text, .. } => Some((update.key.as_str(), text.as_str())),
            _ => None,
        },
        _ => None,
    });
    notices.collect()
}

/// Codex puts the hooks of the main checkout's `config.toml` into the worktree's own layer.
#[test]
fn a_worktree_with_the_main_checkouts_hooks_opens() {
    let hooks = json!({"hooks": {"session_start": []}});
    let own = PathBuf::from("/w/wt/.codex/hooks.json");
    let main = PathBuf::from("/w/main/.codex/config.toml");
    let drive = |shown: &[&PathBuf], config: &Value| {
        let mut open = open_of("/w/wt");
        open.trust = FolderSettings::Use;
        open.shown = shown.iter().copied().cloned().collect();
        Drive::configured(open, json!([project_layer("/w/wt", config.clone())]))
    };
    let asks = |drive: &Drive| {
        let files = vec![PathBuf::from("/w/wt/.codex/config.toml")];
        assert_eq!(drive.failure(), Some(&OpenFailure::FolderFiles { files }));
    };
    let opened = drive(&[&main, &own], &hooks);
    assert_eq!(opened.failure(), None);
    opened.thread_request();

    let more = json!({"hooks": {}, "model": "gpt-a"});
    asks(&drive(&[&main, &own], &more));
    asks(&drive(&[&own], &hooks));
    // A file that is a layer of its own is not where these hooks come from.
    let mut open = open_of("/w/wt");
    open.trust = FolderSettings::Use;
    let above = PathBuf::from("/w/.codex/config.toml");
    open.shown = vec![above, own.clone()];
    let layers = json!([
        project_layer("/w/wt", hooks.clone()),
        project_layer("/w", json!({})),
    ]);
    asks(&Drive::configured(open, layers));
}

fn layer(kind: &str, config: Value) -> Value {
    json!({"name": {"type": kind}, "config": config})
}

fn unreadable() -> OpenFailure {
    OpenFailure::Tool {
        message: "Codex의 답을 읽지 못했습니다.".into(),
    }
}

#[test]
fn a_project_layer_without_its_folder_fails_the_opening() {
    let drive = Drive::configured(open_of("/w"), json!([layer("project", json!({}))]));
    assert_eq!(drive.failure(), Some(&unreadable()));
}

#[test]
fn an_unknown_layer_that_sets_rights_fails_the_opening() {
    let keys = [
        "approval_policy",
        "approvals_reviewer",
        "sandbox_mode",
        "default_permissions",
        "sandbox_workspace_write",
    ];
    for key in keys {
        let value = if key == "sandbox_workspace_write" {
            json!({"network_access": true})
        } else {
            json!("never")
        };
        let layers = json!([layer("later", json!({ key: value }))]);
        let drive = Drive::configured(open_of("/w"), layers);
        assert_eq!(drive.failure(), Some(&unreadable()), "{key}");
    }
    let known = [
        "packagedDefaults",
        "mdm",
        "system",
        "enterpriseManaged",
        "user",
        "sessionFlags",
        "legacyManagedConfigTomlFromFile",
        "legacyManagedConfigTomlFromMdm",
    ];
    for kind in known {
        let layers = json!([layer(kind, json!({"sandbox_mode": "read-only"}))]);
        let drive = Drive::configured(open_of("/w"), layers);
        assert_eq!(
            drive.thread_request()["params"]["sandbox"],
            "read-only",
            "{kind}"
        );
    }
}

#[test]
fn an_unknown_layer_with_only_a_model_opens_with_that_model() {
    let mut open = open_of("/w");
    open.conversation = Some(Conversation {
        id: "t-9".into(),
        used: true,
    });
    let layers = json!([layer("later", json!({"model": "gpt-a"}))]);
    let mut drive = Drive::configured(open, layers);
    assert_eq!(drive.thread_request()["params"]["model"], "gpt-a");
    drive.answer(|_| {});
    assert_eq!(drive.failure(), None);
}

/// Its table could give the user's profile other rights under the same name.
#[test]
fn an_unknown_layer_with_permission_profiles_keeps_the_users_profile_from_being_named() {
    let layers = json!([
        layer("later", json!({"permissions": {"mine": {}}})),
        user_layer(json!({"default_permissions": "mine"})),
    ]);
    let drive = Drive::configured(open_of("/w"), layers.clone());
    assert_eq!(drive.failure(), Some(&OpenFailure::OtherSettings));
    let mut open = open_of("/w");
    open.settings.permission = Some("read-only".into());
    let drive = Drive::configured(open, layers);
    assert_eq!(drive.thread_request()["params"]["sandbox"], "read-only");
}
