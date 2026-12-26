//! Leaving the project out drops the settings below home too. What those forbid is said again, and
//! where that cannot be done the project is not left out.

use super::super::environment::environment_in;
use super::super::trust::HOME;
use super::super::{ASK, trust_files};
use super::{CONTENT, OWN, RULED, policies, root, write};
use crate::adapter::{FolderSettings, Open, Place, TrustFiles};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

/// The content given to a folder, with what the user's variable says.
fn given(
    root: &Path,
    folder: &str,
    variable: Option<&str>,
    trust: FolderSettings,
    permission: Option<&str>,
) -> io::Result<Value> {
    let folder = root.join(folder);
    fs::create_dir_all(&folder).expect("folder");
    let var = |name: &str| variable.filter(|_| name == CONTENT).map(OsString::from);
    let mut open = Open {
        trust,
        ..Open::default()
    };
    open.settings.permission = permission.map(str::to_owned);
    let place = Place {
        folder: &folder,
        home: &root.join("home"),
        var: &var,
        command: "opencode",
    };
    let TrustFiles { without, note, .. } = trust_files(&place).expect("readable");
    assert_eq!(without, note.is_none());
    assert!(without || note.as_deref() == Some(HOME));
    let result = environment_in(&root.join("etc"), &place, &open);
    if trust == FolderSettings::Without {
        assert_eq!(result.is_ok(), without);
    }
    let variables = result?;
    let (name, text) = variables.last().expect("content");
    assert_eq!(*name, CONTENT);
    Ok(serde_json::from_str(text).expect("JSON"))
}

/// The last policies have reading asked, whatever ours say before them.
fn asks_to_read(value: &Value) -> bool {
    let reading =
        ["read:*", "grep:*", "glob:*"].map(|name| policy("experimental.tool.auto", name, "deny"));
    let all = value["policies"].as_array().expect("policies");
    all.ends_with(&reading)
}

/// An agent file for one of OpenCode's own agents may forbid it to read a file. That is not read,
/// and our rules come after it.
#[test]
fn reading_is_asked_beside_a_file_for_one_of_its_agents() {
    let asked = |file: Option<(&str, &str)>| {
        let (_keep, root) = root();
        write(&root, OWN, RULED);
        if let Some((file, text)) = file {
            write(&root, &format!("home/.config/opencode/{file}"), text);
        }
        let trust = FolderSettings::NotAsked;
        asks_to_read(&given(&root, "up/p", None, trust, Some(ASK)).expect("holds"))
    };
    assert!(!asked(None));
    for (file, text) in [
        ("agents/build.md", ""),
        ("agent/explore.md", ""),
        ("mode/plan.md", ""),
        ("modes/general.md", ""),
        ("agents/mine.md", "---\nname: build\n---\n"),
        ("agents/team/mine.md", "---\n\"name\" : 'plan'\n---\n"),
        // YAML allows more than a word behind the colon, which is not read.
        ("agents/mine.md", "---\nname: >-\n  build\n---\n"),
        ("agents/mine.md", "---\r\nname: |\r\n  build\r\n---\r\n"),
        ("agents/mine.md", "---\nname:\n  build\n---\n"),
        ("agents/mine.md", "---\n? name\n: build\n---\n"),
        ("agents/mine.md", "---\nname: \"b\\u0075ild\"\n---\n"),
        ("agents/mine.md", "---\nname: \"\\\n  build\"\n---\n"),
        ("agents/mine.md", "---\nname: *other\n---\n"),
        ("agents/mine.md", "---\nname: build # mine\n---\n"),
        ("agents/mine.md", "---\n{name: build}\n---\n"),
    ] {
        assert!(asked(Some((file, text))), "{file}: {text}");
    }
    for (file, text) in [
        (
            "agents/mine.md",
            "---\nname: code-explore\n---\nPlan, then build.",
        ),
        (
            "agents/mine.md",
            "---\nname: \"my build-helper\"\n---\nThe\nname of it: build",
        ),
        // Its name is `team/build`.
        ("agents/team/build.md", ""),
        ("agents/build.txt", ""),
    ] {
        assert!(!asked(Some((file, text))), "{file}: {text}");
    }
}

fn policy(action: &str, resource: &str, effect: &str) -> Value {
    json!({"action": action, "resource": resource, "effect": effect})
}

/// OpenCode goes through the files backwards, so what the last file says comes first and an
/// exception stays one.
#[test]
fn what_policies_below_home_forbid_is_said_again() {
    let (_keep, root) = root();
    write(&root, OWN, RULED);
    let auto = "experimental.tool.auto";
    let says = |list: &[Value]| json!({"policies": list}).to_string();
    let plain = [
        policy("tool.use", "shell:git *", "allow"),
        policy(auto, "read:a", "deny"),
    ];
    write(&root, "home/opencode.json", &says(&plain));
    let own = [
        policy("tool.use", "shell:*", "deny"),
        policy(auto, "*", "allow"),
    ];
    write(&root, "home/.opencode/opencode.json", &says(&own));
    let older = [policy("provider.use", "x", "deny")];
    let newer = [policy("tool.use", "read:secret.txt", "deny")];
    let both = json!({"experimental": {"policies": older}, "policies": newer});
    write(
        &root,
        "home/.opencode/opencode.jsonc",
        &format!("// mine\n{both}"),
    );
    let mine = [
        policy(auto, "grep:*", "deny"),
        policy("tool.use", "edit:*", "allow"),
    ];
    let users = [&mine[..], &older, &newer, &own, &plain].concat();
    let without = FolderSettings::Without;
    assert_eq!(
        given(&root, "home/p", Some(&says(&mine)), without, None).expect("holds"),
        json!({"policies": users})
    );
    // Ours ask, and the user's own asking stays behind our `allow` for reading.
    let ours = policies();
    let asked = [
        policy(auto, "grep:*", "deny"),
        policy(auto, "read:a", "deny"),
    ];
    let all = [&users[..], ours.as_array().expect("list"), &asked].concat();
    for trust in [FolderSettings::NotAsked, without] {
        let value = given(&root, "home/p", Some(&says(&mine)), trust, Some(ASK)).expect("holds");
        assert_eq!(value["policies"], json!(all));
    }
    // Outside home OpenCode does not read those files.
    assert_eq!(
        given(&root, "up/p", None, without, None).expect("holds"),
        json!({})
    );
}

#[test]
fn what_cannot_be_said_again_keeps_the_project_in() {
    let entry = |name: &str, field: Value| json!({"agents": {name: field}}).to_string();
    let rule = json!([{"action": "shell", "resource": "*", "effect": "deny"}]);
    let own = "home/.opencode/opencode.json";
    for (file, text) in [
        ("home/.opencode/agent/a.md", String::new()),
        ("home/.opencode/agents/team/build.md", String::new()),
        ("home/.opencode/mode/a.md", String::new()),
        ("home/.opencode/modes/a.md", String::new()),
        (own, entry("mine", json!({"permissions": rule}))),
        (own, entry("mine", json!({"disabled": true}))),
        (
            "home/opencode.jsonc",
            r#"{"agent": {"mine": {"permission": {"bash": "deny"}}}}"#.into(),
        ),
        (own, r#"{"mode": {"mine": {"tools": {}}}}"#.into()),
        // What such a file forbids is not known.
        (own, "{".into()),
    ] {
        let (_keep, root) = root();
        write(&root, OWN, RULED);
        write(&root, file, &text);
        let without = |folder: &str| given(&root, folder, None, FolderSettings::Without, None);
        let error = without("home/p").expect_err("cannot hold");
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{file}: {text}");
        without("up/p").expect("not read from there");
        // Asking still covers commands and edits, but not what a file could not tell.
        let asked = given(&root, "home/p", None, FolderSettings::NotAsked, Some(ASK));
        match asked {
            // An agent may have been forbidden to read: then that is asked too.
            Ok(value) => assert!(asks_to_read(&value), "{file}: {text}"),
            Err(error) => assert_eq!((text.as_str(), error.kind()), ("{", ErrorKind::InvalidData)),
        }
    }
    let (_keep, root) = root();
    write(&root, OWN, RULED);
    fs::create_dir_all(root.join("home/.opencode/agents")).expect("folder");
    write(&root, own, &entry("mine", json!({"system": "s"})));
    let without = || given(&root, "home/p", None, FolderSettings::Without, None);
    without().expect("nothing is forbidden");
    std::os::unix::fs::symlink("gone", root.join("home/.opencode/modes")).expect("link");
    without().expect_err("cannot be looked at");
}

/// What the user's other files switch on may be off in the files below home, which are left out with
/// the project.
#[test]
fn what_may_switch_something_off_below_home_keeps_the_project_in() {
    for setting in [
        r#"{"mcp": {"x": {"enabled": false}}}"#,
        r#"{"disabled_providers": ["x"]}"#,
        r#"{"enabled_providers": ["x"]}"#,
        r#"{"automations": false}"#,
        r#"{"formatter": false}"#,
        r#"{"lsp": false}"#,
        r#"{"plugins": {"x": false}}"#,
        r#"{"share": "disabled"}"#,
    ] {
        for file in ["home/opencode.json", "home/.opencode/opencode.jsonc"] {
            let (_keep, root) = root();
            write(&root, OWN, RULED);
            write(&root, file, setting);
            let without = |folder: &str| given(&root, folder, None, FolderSettings::Without, None);
            let error = without("home/p").expect_err("may come back");
            assert_eq!(error.kind(), ErrorKind::InvalidInput, "{file}: {setting}");
            without("up/p").expect("not read from there");
            // That is no right of an agent: asking holds, and reading stays unasked.
            let asked = given(&root, "home/p", None, FolderSettings::NotAsked, Some(ASK));
            assert!(!asks_to_read(&asked.expect("holds")), "{file}: {setting}");
        }
    }
}

/// An agent that was switched off below home does not come back.
#[test]
fn an_agent_switched_off_below_home_stays_off() {
    let (_keep, root) = root();
    write(&root, OWN, RULED);
    write(
        &root,
        "home/opencode.json",
        r#"{"agent": {"plan": {"disable": true}, "build": {"disable": false}}}"#,
    );
    let without = FolderSettings::Without;
    let ruled: Value = serde_json::from_str(RULED).expect("JSON");
    assert_eq!(
        given(&root, "home/p", None, without, None).expect("holds"),
        json!({"permissions": ruled["permissions"], "agents": {"plan": {"disabled": true}}})
    );
    // The variable is read later.
    let on = r#"{"agents": {"plan": {}}}"#;
    let value = given(&root, "home/p", Some(on), without, None).expect("holds");
    assert_eq!(value["agents"], json!({"plan": {}}));
}
