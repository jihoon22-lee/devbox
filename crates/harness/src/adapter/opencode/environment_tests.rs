use super::{ASK, environment};
use crate::adapter::{FolderSettings, Open, Place};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const DISABLE: &str = "OPENCODE_DISABLE_PROJECT_CONFIG";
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
    environment(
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
            assert_eq!((name, text.as_str()), (DISABLE, "1"));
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
    write(&root, OWN, r#"{"permissions":[]}"#);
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
        (vec![DISABLE, CONTENT], json!({"permissions": rules()}))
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
    write(&root, OWN, r#"{"permissions":[]}"#);
    for trust in [FolderSettings::NotAsked, FolderSettings::Without] {
        assert_eq!(
            given(&root, None, trust, Some(ASK)),
            (
                vec![DISABLE, CONTENT],
                json!({"permissions": rules(), "default_agent": "build", "agents": agents()})
            )
        );
    }
}

#[test]
fn without_the_folder_its_instructions_stay() {
    let (_keep, root) = root();
    write(&root, OWN, r#"{"permissions":[]}"#);
    let without = |root: &Path| given(root, None, FolderSettings::Without, None);
    assert_eq!(without(&root), (vec![DISABLE, CONTENT], json!({})));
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
            vec![DISABLE, CONTENT],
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
    expected_agents["build"]["prompt"] = json!("p");
    expected_agents["mine"] = json!({});
    let instructions = root.join("up/AGENTS.md");
    assert_eq!(
        value,
        json!({
            "model": "m",
            "permissions": rules(),
            "default_agent": "build",
            "agents": expected_agents,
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

/// The old name says the same thing, so it would stand next to the rules given here.
#[test]
fn asking_drops_the_old_name_of_the_rules() {
    let (_keep, root) = root();
    let own = r#"{"permission":"allow","agents":{"build":{"permission":"allow"},
        "plan":{"permission":{"bash":"allow"}},"mine":{"permission":"allow"}}}"#;
    let (_, value) = given(&root, Some(own), FolderSettings::NotAsked, Some(ASK));
    let mut expected = agents();
    expected["mine"] = json!({"permission": "allow"});
    assert_eq!(
        value,
        json!({"permissions": rules(), "default_agent": "build", "agents": expected})
    );
}

/// Read as a settings file is, or the rules that count as the user's own would be dropped.
#[test]
fn the_users_own_value_may_have_comments() {
    let (_keep, root) = root();
    let own = "{\"permissions\": [], // mine\n}";
    assert_eq!(
        given(&root, Some(own), FolderSettings::Without, None),
        (vec![DISABLE, CONTENT], json!({"permissions": []}))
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
        variables[1].1.starts_with(&own[..own.len() - 1]),
        "{}",
        variables[1].1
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
    ] {
        let error = run(&root, command, None, trust, permission).expect_err("cannot hold");
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
    }
}
