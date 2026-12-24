use super::environment::environment_in;
use super::{ASK, permissions_in};
use crate::adapter::{FolderSettings, Open, Place};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const DISABLE: [&str; 2] = [
    "OPENCODE_DISABLE_PROJECT_CONFIG",
    "OPENCODE_CONFIG_PROJECT_DISABLE",
];
const RULED: &str = r#"{"permissions":[{"action":"shell","resource":"*","effect":"ask"}]}"#;
const CONTENT: &str = "OPENCODE_CONFIG_CONTENT";
const OWN: &str = "home/.config/opencode/opencode.json";

fn write(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, text).expect("file");
}

/// A root with the folder `up/p` and a home of its own.
fn root() -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().expect("folder");
    let root = fs::canonicalize(folder.path()).expect("real path");
    fs::create_dir_all(root.join("up/p")).expect("folder");
    (folder, root)
}

fn run(
    root: &Path,
    command: &str,
    content: Option<&str>,
    trust: FolderSettings,
    permission: Option<&str>,
) -> std::io::Result<Vec<(&'static str, String)>> {
    let var = |name: &str| -> Option<OsString> {
        content.filter(|_| name == CONTENT).map(OsString::from)
    };
    let mut open = Open {
        trust,
        ..Open::default()
    };
    open.settings.permission = permission.map(str::to_owned);
    environment_in(
        &root.join("etc"),
        &Place {
            folder: &root.join("up/p"),
            home: &root.join("home"),
            var: &var,
            command,
        },
        &open,
    )
}

/// The variables, with the content read and its instructions cut to those below the root.
fn given(
    root: &Path,
    content: Option<&str>,
    trust: FolderSettings,
    permission: Option<&str>,
) -> (Vec<&'static str>, Value) {
    let variables = run(root, "opencode", content, trust, permission).expect("holds");
    let names = variables.iter().map(|(name, _)| *name).collect();
    let mut value = Value::Null;
    for (name, text) in variables {
        if name == CONTENT {
            value = serde_json::from_str(&text).expect("JSON");
        } else {
            assert!(DISABLE.contains(&name) && text == "1", "{name}={text}");
        }
    }
    if let Some(instructions) = value.get_mut("instructions").and_then(Value::as_array_mut) {
        instructions.retain(|file| {
            let file = Path::new(file.as_str().expect("text"));
            file.is_relative() || file.starts_with(root)
        });
    }
    (names, value)
}

fn rules() -> Value {
    json!([
        {"action":"*","resource":"*","effect":"ask"},
        {"action":"read","resource":"*","effect":"allow"},
        {"action":"grep","resource":"*","effect":"allow"},
        {"action":"glob","resource":"*","effect":"allow"},
        {"action":"question","resource":"*","effect":"allow"},
        {"action":"todowrite","resource":"*","effect":"allow"},
        {"action":"read","resource":"*.env","effect":"ask"},
        {"action":"read","resource":"*.env.*","effect":"ask"}
    ])
}

fn agents() -> Value {
    let own = json!({"permissions": rules()});
    json!({"build": own, "plan": own, "general": own, "explore": own})
}

#[test]
fn the_users_own_rules_are_left_alone() {
    let (_keep, root) = root();
    write(&root, OWN, RULED);
    for trust in [FolderSettings::Use, FolderSettings::NotAsked] {
        assert_eq!(given(&root, None, trust, None), (vec![], Value::Null));
    }
}

#[test]
fn nobody_chose_so_opencode_asks() {
    let (_keep, root) = root();
    for trust in [FolderSettings::Use, FolderSettings::NotAsked] {
        assert_eq!(
            given(&root, None, trust, None),
            (vec![CONTENT], json!({"permissions": rules()}))
        );
    }
    assert_eq!(
        given(&root, None, FolderSettings::Without, None),
        (
            vec![DISABLE[0], DISABLE[1], CONTENT],
            json!({"permissions": rules()})
        )
    );
    let decided = run(
        &root,
        "OPENCODE_CONFIG_CONTENT='{}' opencode",
        None,
        FolderSettings::NotAsked,
        None,
    );
    assert_eq!(decided.expect("holds"), []);
}

#[test]
fn asking_covers_every_agent() {
    let (_keep, root) = root();
    write(&root, OWN, RULED);
    for trust in [FolderSettings::NotAsked, FolderSettings::Without] {
        assert_eq!(
            given(&root, None, trust, Some(ASK)),
            (
                vec![DISABLE[0], DISABLE[1], CONTENT],
                json!({
                    "permissions": rules(),
                    "default_agent": "build",
                    "agents": agents(),
                    "policies": policies(),
                })
            )
        );
    }
}

#[test]
fn without_the_folder_its_instructions_stay() {
    let (_keep, root) = root();
    write(&root, OWN, RULED);
    let without = |root: &Path| given(root, None, FolderSettings::Without, None);
    assert_eq!(
        without(&root),
        (vec![DISABLE[0], DISABLE[1], CONTENT], json!({}))
    );
    write(&root, "CLAUDE.md", "");
    write(&root, "up/p/CLAUDE.md", "");
    let file = |name: &str| root.join(name).to_str().expect("UTF-8").to_owned();
    assert_eq!(
        without(&root).1,
        json!({"instructions": [file("up/p/CLAUDE.md"), file("CLAUDE.md")]})
    );
    write(&root, "up/AGENTS.md", "");
    write(&root, "up/p/AGENTS.md", "");
    assert_eq!(
        without(&root),
        (
            vec![DISABLE[0], DISABLE[1], CONTENT],
            json!({"instructions": [file("up/p/AGENTS.md"), file("up/AGENTS.md")]})
        )
    );
}

#[test]
fn the_users_own_value_stays_below_ours() {
    let (_keep, root) = root();
    write(&root, "up/AGENTS.md", "");
    let own = r#"{"model":"m","permissions":[{"action":"*","resource":"*","effect":"allow"}],
        "agents":{"build":{"prompt":"p"},"mine":{}},"instructions":["a.md"]}"#;
    let (_, value) = given(&root, Some(own), FolderSettings::NotAsked, Some(ASK));
    let mut expected_agents = agents();
    expected_agents["mine"] = json!({});
    let instructions = root.join("up/AGENTS.md");
    assert_eq!(
        value,
        json!({
            "model": "m",
            "permissions": rules(),
            "default_agent": "build",
            "agents": expected_agents,
            "policies": policies(),
            "instructions": ["a.md", instructions.to_str().expect("UTF-8")],
        })
    );
    let ours = given(&root, None, FolderSettings::NotAsked, Some(ASK));
    for broken in ["[]", "{\"model\":"] {
        assert_eq!(
            given(&root, Some(broken), FolderSettings::NotAsked, Some(ASK)),
            ours,
            "{broken}"
        );
    }
}

/// Read as a settings file is, or the rules that count as the user's own would be dropped.
#[test]
fn the_users_own_value_may_have_comments() {
    let (_keep, root) = root();
    let own = format!("{}, // mine\n}}", &RULED[..RULED.len() - 1]);
    assert_eq!(
        given(&root, Some(&own), FolderSettings::Without, None),
        (
            vec![DISABLE[0], DISABLE[1], CONTENT],
            serde_json::from_str(RULED).expect("JSON")
        )
    );
}

/// OpenCode lets the last match win, so the order of the user's keys is part of their meaning.
#[test]
fn the_users_order_of_keys_is_kept() {
    let (_keep, root) = root();
    let own = r#"{"permission":{"bash":{"z *":"allow","a *":"deny"}}}"#;
    let variables =
        run(&root, "opencode", Some(own), FolderSettings::Without, None).expect("holds");
    assert!(
        variables[2].1.starts_with(&own[..own.len() - 1]),
        "{}",
        variables[2].1
    );
}

#[test]
fn a_request_that_cannot_hold_is_an_error() {
    let (_keep, root) = root();
    let command = "OPENCODE_DISABLE_PROJECT_CONFIG=0 opencode";
    for (command, trust, permission) in [
        (command, FolderSettings::NotAsked, Some(ASK)),
        (command, FolderSettings::Without, None),
        ("opencode", FolderSettings::Use, Some(ASK)),
        (
            "OPENCODE_CONFIG_PROJECT_DISABLE= opencode",
            FolderSettings::Without,
            None,
        ),
        // Nothing may look chosen while nothing is asked.
        ("opencode", FolderSettings::NotAsked, Some("default")),
        ("opencode", FolderSettings::Use, Some("")),
    ] {
        let error = run(&root, command, None, trust, permission).expect_err("cannot hold");
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
    }
}

/// Only a command that sets the settings themselves decides what is asked.
#[test]
fn a_command_that_only_keeps_the_project_out_still_gets_the_rules() {
    let (_keep, root) = root();
    for command in [
        "OPENCODE_DISABLE_PROJECT_CONFIG=1 opencode",
        "OPENCODE_CONFIG_PROJECT_DISABLE=1 opencode",
    ] {
        let variables = run(&root, command, None, FolderSettings::NotAsked, None).expect("holds");
        assert_eq!(variables.len(), 1, "{command}");
        assert_eq!(variables[0].0, CONTENT);
    }
}

fn policies() -> Value {
    let policy = |resource: &str, effect: &str| json!({"action": "experimental.tool.auto", "resource": resource, "effect": effect});
    json!([
        policy("*", "deny"),
        policy("read:*", "allow"),
        policy("grep:*", "allow"),
        policy("glob:*", "allow"),
        policy("question:*", "allow"),
        policy("todowrite:*", "allow"),
    ])
}

#[test]
fn the_users_own_policies_come_before_ours() {
    let (_keep, root) = root();
    let own =
        r#"{"policies":[{"action":"experimental.tool.auto","resource":"*","effect":"allow"}]}"#;
    let (_, value) = given(&root, Some(own), FolderSettings::NotAsked, Some(ASK));
    let mut expected = vec![json!(
        {"action": "experimental.tool.auto", "resource": "*", "effect": "allow"}
    )];
    expected.extend(policies().as_array().expect("list").iter().cloned());
    assert_eq!(value["policies"], Value::Array(expected));
}

fn deny(action: &str, resource: &str) -> Value {
    json!({"action": action, "resource": resource, "effect": "deny"})
}

fn with(mut list: Value, more: &[Value]) -> Value {
    list.as_array_mut().expect("list").extend_from_slice(more);
    list
}

/// A rule of ours would win over an earlier denial of the user, so the denials follow it.
#[test]
fn what_the_user_forbade_stays_forbidden() {
    let (_keep, root) = root();
    write(
        &root,
        OWN,
        r#"{
            "permissions": [{"action":"read","resource":"secret.txt","effect":"deny"},
                            {"action":"shell","resource":"*","effect":"allow"}],
            "permission": {"bash": "deny", "task": "allow", "write": {"*.key": "deny", "a": "ask"}},
            "tools": {"webfetch": false, "read": true},
            "agent": {"build": {"permission": "deny"}},
            "mode": {"plan": {"tools": {"apply_patch": false}}},
            "agents": {"general": {"permissions": [{"action":"grep","resource":"x","effect":"deny"}]},
                       "mine": {"permission": "deny"}},
        }"#,
    );
    let top = [
        deny("read", "secret.txt"),
        deny("shell", "*"),
        deny("edit", "*.key"),
        deny("webfetch", "*"),
    ];
    let variable = r#"{"permission":"ask",
        "agents":{"explore":{"permission":{"task":"deny"},"steps":"x"}}}"#;
    let (_, value) = given(&root, Some(variable), FolderSettings::NotAsked, Some(ASK));
    assert_eq!(value["permissions"], with(rules(), &top));
    assert!(value.get("permission").is_none());
    let own = |more: &[Value]| json!({"permissions": with(with(rules(), &top), more)});
    assert_eq!(
        value["agents"],
        json!({
            "build": own(&[deny("*", "*")]),
            "plan": own(&[deny("edit", "*")]),
            "general": own(&[deny("grep", "x")]),
            // The user's entry is dropped whole: one field of a wrong type and OpenCode drops
            // our rules with it.
            "explore": own(&[deny("subagent", "*")]),
        })
    );
}

/// Without our own `ask` the agents of the user's files stay, so only the top level follows.
#[test]
fn what_the_user_forbade_stays_forbidden_when_nobody_chose() {
    let (_keep, root) = root();
    write(&root, OWN, r#"{"tools":{"bash":false}}"#);
    write(
        &root,
        "up/p/opencode.json",
        r#"{"tools":{"webfetch":false}}"#,
    );
    let shell = [deny("shell", "*")];
    assert_eq!(
        given(&root, None, FolderSettings::NotAsked, None).1,
        json!({"permissions": with(rules(), &shell)})
    );
    let variables = run_shown(&root, &["up/p/opencode.json"]);
    let value: Value = serde_json::from_str(&variables[0].1).expect("JSON");
    assert_eq!(
        value["permissions"],
        with(rules(), &[deny("shell", "*"), deny("webfetch", "*")])
    );
}

fn run_shown(root: &Path, shown: &[&str]) -> Vec<(&'static str, String)> {
    let open = Open {
        trust: FolderSettings::Use,
        shown: shown.iter().map(|file| root.join(file)).collect(),
        ..Open::default()
    };
    environment_in(
        &root.join("etc"),
        &Place {
            folder: &root.join("up/p"),
            home: &root.join("home"),
            var: &|_| None,
            command: "opencode",
        },
        &open,
    )
    .expect("holds")
}

/// What such a file forbids cannot be known.
#[test]
fn a_settings_file_that_cannot_be_read_keeps_ask_from_opening() {
    for broken in ["{", "[]", "\u{0}"] {
        let (_keep, root) = root();
        write(&root, OWN, broken);
        let error = run(&root, "opencode", None, FolderSettings::NotAsked, Some(ASK))
            .expect_err("cannot hold");
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{broken}");
        // Without a choice the rules still go, as nothing is known to be decided.
        assert_eq!(
            given(&root, None, FolderSettings::NotAsked, None).1,
            json!({"permissions": rules()})
        );
    }
    let (_keep, root) = root();
    write(&root, OWN, " // nothing yet\n");
    run(&root, "opencode", None, FolderSettings::NotAsked, Some(ASK)).expect("says nothing");
    fs::remove_file(root.join(OWN)).expect("file");
    std::os::unix::fs::symlink("gone", root.join(OWN)).expect("link");
    let error =
        run(&root, "opencode", None, FolderSettings::NotAsked, Some(ASK)).expect_err("cannot hold");
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
}

/// The system's files win over the variable.
#[test]
fn a_file_of_the_system_takes_asking_away() {
    for name in ["etc/opencode.json", "etc/opencode.jsonc"] {
        let (_keep, root) = root();
        let system = root.join("etc");
        let offered = || permissions_in(&system, FolderSettings::NotAsked, "opencode").len();
        assert_eq!(offered(), 1);
        write(&root, name, "{}");
        assert_eq!(offered(), 0, "{name}");
        let error = run(&root, "opencode", None, FolderSettings::NotAsked, Some(ASK))
            .expect_err("cannot hold");
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{name}");
    }
}

/// Under `ask` the project is left out, and with it the settings below home.
#[test]
fn what_is_forbidden_below_home_stays_when_the_project_is_left_out() {
    let (_keep, root) = root();
    let denial = r#"{"permissions":[{"action":"read","resource":"secret.txt","effect":"deny"}]}"#;
    write(&root, "home/.opencode/opencode.json", denial);
    let folder = root.join("home/p");
    fs::create_dir_all(&folder).expect("folder");
    let mut open = Open::default();
    open.settings.permission = Some(ASK.into());
    let variables = environment_in(
        &root.join("etc"),
        &Place {
            folder: &folder,
            home: &root.join("home"),
            var: &|_| None,
            command: "opencode",
        },
        &open,
    )
    .expect("holds");
    let value: Value = serde_json::from_str(&variables[2].1).expect("JSON");
    assert_eq!(
        value["permissions"],
        with(rules(), &[deny("read", "secret.txt")])
    );
}

/// OpenCode drops the settings below home with the project, so what they say decides nothing.
#[test]
fn a_rule_the_command_leaves_out_decides_nothing() {
    let (_keep, root) = root();
    write(&root, "home/opencode.json", RULED);
    let folder = root.join("home/p");
    fs::create_dir_all(&folder).expect("folder");
    let names = |command: &str| -> Vec<&'static str> {
        environment_in(
            &root.join("etc"),
            &Place {
                folder: &folder,
                home: &root.join("home"),
                var: &|_| None,
                command,
            },
            &Open {
                trust: FolderSettings::NotAsked,
                ..Open::default()
            },
        )
        .expect("holds")
        .into_iter()
        .map(|(name, _)| name)
        .collect()
    };
    assert!(names("opencode").is_empty());
    for command in [
        "OPENCODE_DISABLE_PROJECT_CONFIG=1 opencode",
        "OPENCODE_CONFIG_PROJECT_DISABLE=1 opencode",
    ] {
        assert_eq!(names(command), [CONTENT], "{command}");
    }
}
