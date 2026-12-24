use super::environment::environment_in;
use super::{ASK, permissions_in};
use crate::adapter::{FolderSettings, Open, Place};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

mod commands;
mod denials;
mod home;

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

fn deny(action: &str, resource: &str) -> Value {
    json!({"action": action, "resource": resource, "effect": "deny"})
}

fn with(mut list: Value, more: &[Value]) -> Value {
    list.as_array_mut().expect("list").extend_from_slice(more);
    list
}

/// What keeps the plan agent refusing edits, then the user's denials once more.
fn plan(root: &Path, denials: &[Value]) -> Value {
    let plans = root.join("home/.opencode/plan/*");
    let plans = plans.to_str().expect("UTF-8");
    let own = json!([
        {"action": "edit", "resource": "*", "effect": "deny"},
        {"action": "edit", "resource": plans, "effect": "ask"},
    ]);
    with(own, denials)
}

fn agents(root: &Path) -> Value {
    let own = json!({"permissions": rules()});
    let planned = with(rules(), plan(root, &[]).as_array().expect("list"));
    json!({"build": own, "plan": {"permissions": planned}, "general": own, "explore": own})
}

/// What is given when nobody chose and nothing is forbidden.
fn unchosen(root: &Path) -> Value {
    json!({"permissions": rules(), "agents": {"plan": {"permissions": plan(root, &[])}}})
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
            (vec![CONTENT], unchosen(&root))
        );
    }
    assert_eq!(
        given(&root, None, FolderSettings::Without, None),
        (vec![DISABLE[0], DISABLE[1], CONTENT], unchosen(&root))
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
    write(
        &root,
        OWN,
        r#"{"permissions":[{"action":"shell","resource":"*","effect":"allow"}]}"#,
    );
    for trust in [FolderSettings::NotAsked, FolderSettings::Without] {
        assert_eq!(
            given(&root, None, trust, Some(ASK)),
            (
                vec![DISABLE[0], DISABLE[1], CONTENT],
                json!({
                    "permissions": rules(),
                    "default_agent": "build",
                    "agents": agents(&root),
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
    let mut expected_agents = agents(&root);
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

/// The last one that matches wins: an `allow` of the user does not lift our asking, and our `allow`
/// for reading does not lift theirs.
#[test]
fn neither_the_users_policies_nor_ours_lift_what_the_other_asks() {
    let (_keep, root) = root();
    let auto = "experimental.tool.auto";
    let own = [
        json!({"action": auto, "resource": "read:*", "effect": "deny"}),
        json!({"action": auto, "resource": "*", "effect": "allow"}),
        json!({"action": "tool.use", "resource": "shell:x", "effect": "deny"}),
    ];
    let text = json!({"policies": own}).to_string();
    let mut expected = own.to_vec();
    expected.extend(policies().as_array().expect("list").iter().cloned());
    expected.push(own[0].clone());
    let (_, value) = given(&root, Some(&text), FolderSettings::NotAsked, Some(ASK));
    assert_eq!(value["policies"], json!(expected));
    let command = "npx opencode";
    let moved = run(&root, command, Some(&text), FolderSettings::NotAsked, None).expect("holds");
    let value: Value = serde_json::from_str(&moved[0].1).expect("JSON");
    assert_eq!(value, json!({"policies": expected}));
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
            unchosen(&root)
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

/// An agent of the system may allow what is asked.
#[test]
fn an_agent_file_of_the_system_takes_asking_away() {
    for file in [
        "etc/agent/build.md",
        "etc/agents/mine.md",
        "etc/mode/plan.md",
        "etc/modes/a.md",
    ] {
        let (_keep, root) = root();
        let system = root.join("etc");
        fs::create_dir_all(system.join("agents")).expect("folder");
        let offered = || permissions_in(&system, FolderSettings::NotAsked, "opencode").len();
        assert_eq!(offered(), 1, "an empty folder says nothing");
        write(&root, file, "");
        assert_eq!(offered(), 0, "{file}");
        let error = run(&root, "opencode", None, FolderSettings::NotAsked, Some(ASK))
            .expect_err("cannot hold");
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{file}");
    }
}
