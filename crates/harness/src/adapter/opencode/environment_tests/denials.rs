//! What the user forbade stays forbidden under our rules.

use super::super::ASK;
use super::super::environment::environment_in;
use super::{CONTENT, OWN, deny, given, plan, root, rules, with, write};
use crate::adapter::{FolderSettings, Open, Place};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use std::path::Path;

fn rule(action: &str, resource: &str, effect: &str) -> Value {
    json!({"action": action, "resource": resource, "effect": effect})
}

fn ask_of(action: &str, resource: &str) -> Value {
    rule(action, resource, "ask")
}

/// A rule of ours would win over a `deny` or an `ask` of the user, so those follow ours, and an
/// exception to a denial is asked.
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
        deny("shell", "*"),
        deny("edit", "*.key"),
        ask_of("edit", "a"),
        deny("read", "secret.txt"),
        ask_of("shell", "*"),
        deny("webfetch", "*"),
        ask_of("*", "*"),
    ];
    let variable = r#"{"permission":"ask",
        "agents":{"explore":{"permission":{"task":"deny"},"steps":"x"}}}"#;
    let (_, value) = given(&root, Some(variable), FolderSettings::NotAsked, Some(ASK));
    assert_eq!(value["permissions"], with(rules(), &top));
    assert!(value.get("permission").is_none());
    let own = |more: &[Value]| json!({"permissions": with(with(rules(), &top), more)});
    let agents = &value["agents"];
    // Everything after a denial of everything is an exception to it.
    let build = agents["build"]["permissions"].as_array().expect("list");
    assert_eq!(
        build[rules().as_array().expect("list").len() + top.len()],
        deny("*", "*")
    );
    assert_eq!(agents["general"], own(&[deny("grep", "x")]));
    // The user's entry is dropped whole: one field of a wrong type and OpenCode drops our rules
    // with it.
    assert_eq!(agents["explore"], own(&[deny("subagent", "*")]));
    let planned = agents["plan"]["permissions"].as_array().expect("list");
    let denied = [
        deny("shell", "*"),
        deny("edit", "*.key"),
        deny("read", "secret.txt"),
        deny("webfetch", "*"),
        deny("edit", "*"),
    ];
    let tail = plan(&root, &denied);
    let tail = tail.as_array().expect("list");
    assert_eq!(&planned[planned.len() - tail.len()..], tail);
}

#[test]
fn an_exception_to_a_denial_is_asked() {
    let top = |own: &str| {
        let (_keep, root) = root();
        write(&root, OWN, own);
        let (_, value) = given(&root, None, FolderSettings::NotAsked, Some(ASK));
        let all = value["permissions"].as_array().expect("list");
        Value::Array(all[rules().as_array().expect("list").len()..].to_vec())
    };
    assert_eq!(
        top(r#"{"permission":{"bash":{"*":"deny","git *":"allow","git push *":"deny"}}}"#),
        json!([
            deny("shell", "*"),
            ask_of("shell", "git *"),
            deny("shell", "git push *")
        ])
    );
    // What stands before the first denial is taken back by it.
    assert_eq!(
        top(r#"{"permission":{"bash":{"git *":"allow","*":"deny"}}}"#),
        json!([deny("shell", "*")])
    );
    assert_eq!(
        top(
            r#"{"permissions":[{"action":"*","resource":"*","effect":"deny"},
            {"action":"read","resource":"*","effect":"allow"}]}"#
        ),
        json!([deny("*", "*"), ask_of("read", "*")])
    );
    // A later rule for everything says nothing about the denied action in particular.
    assert_eq!(
        top(r#"{"permission":{"bash":"deny","*":"allow","edit":"allow"}}"#),
        json!([deny("shell", "*")])
    );
}

/// The files are taken in the order OpenCode takes them, the variable last.
#[test]
fn an_exception_counts_where_opencode_would_read_it() {
    let (_keep, root) = root();
    write(&root, OWN, r#"{"permission":{"bash":"deny"}}"#);
    write(
        &root,
        "own.json",
        r#"{"permission":{"bash":{"a":"allow"}}}"#,
    );
    write(
        &root,
        "home/opencode.json",
        r#"{"permission":{"bash":{"b":"allow"}}}"#,
    );
    let folder = root.join("home/p");
    fs::create_dir_all(&folder).expect("folder");
    let config = root.join("own.json").into_os_string();
    let content = r#"{"permission":{"bash":{"c":"deny"}}}"#;
    let var = |name: &str| match name {
        "OPENCODE_CONFIG" => Some(config.clone()),
        CONTENT => Some(OsString::from(content)),
        _ => None,
    };
    let mut open = Open::default();
    open.settings.permission = Some(ASK.into());
    let variables = environment_in(
        &root.join("etc"),
        &Place {
            folder: &folder,
            home: &root.join("home"),
            var: &var,
            command: "opencode",
        },
        &open,
    )
    .expect("holds");
    let value: Value = serde_json::from_str(&variables[2].1).expect("JSON");
    assert_eq!(
        value["permissions"],
        with(
            rules(),
            &[
                deny("shell", "*"),
                ask_of("shell", "a"),
                ask_of("shell", "b"),
                deny("shell", "c")
            ]
        )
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
    let expected = |denials: &[Value]| {
        json!({"permissions": with(rules(), denials),
               "agents": {"plan": {"permissions": plan(&root, denials)}}})
    };
    assert_eq!(
        given(&root, None, FolderSettings::NotAsked, None).1,
        expected(&[deny("shell", "*")])
    );
    let variables = run_shown(&root, &["up/p/opencode.json"]);
    let value: Value = serde_json::from_str(&variables[0].1).expect("JSON");
    assert_eq!(
        value,
        expected(&[deny("shell", "*"), deny("webfetch", "*")])
    );
}

/// The plan agent's own entry of the user's variable is added to, not replaced.
#[test]
fn the_plan_rules_are_added_to_the_users_entry() {
    let (_keep, root) = root();
    let own = r#"{"agents":{"plan":{"system":"s","permissions":[{"action":"grep","resource":"*","effect":"allow"}]},"mine":{}}}"#;
    let (_, value) = given(&root, Some(own), FolderSettings::NotAsked, None);
    let mut added = vec![rule("grep", "*", "allow")];
    added.extend(plan(&root, &[]).as_array().expect("list").iter().cloned());
    assert_eq!(
        value["agents"],
        json!({"plan": {"system": "s", "permissions": added}, "mine": {}})
    );
}

/// OpenCode takes an entry in the new form for the whole of one in the old form, so what that one
/// says about rights goes into ours.
#[test]
fn the_plan_entry_of_the_old_form_keeps_its_rules() {
    let (_keep, root) = root();
    for container in ["agent", "mode"] {
        let own = json!({container: {"plan": {
            "permission": {"bash": {"*": "deny", "git *": "allow"}, "read": "ask"},
            "tools": {"webfetch": false},
        }}});
        let denied = [deny("shell", "*"), deny("webfetch", "*")];
        let mut rules = vec![
            deny("shell", "*"),
            rule("shell", "git *", "allow"),
            ask_of("read", "*"),
            deny("webfetch", "*"),
        ];
        rules.extend(
            plan(&root, &denied)
                .as_array()
                .expect("list")
                .iter()
                .cloned(),
        );
        let (_, value) = given(
            &root,
            Some(&own.to_string()),
            FolderSettings::NotAsked,
            None,
        );
        assert_eq!(value["agents"], json!({"plan": {"permissions": rules}}));
    }
}

/// Any later entry of an agent brings it back.
#[test]
fn an_agent_the_user_switched_off_stays_off() {
    let (_keep, root) = root();
    let nobody = |variable: &Value| {
        let text = variable.to_string();
        given(&root, Some(&text), FolderSettings::NotAsked, None).1
    };
    let old = json!({"agent": {"plan": {"disable": true}}});
    let value = nobody(&old);
    assert_eq!(value["agent"], old["agent"]);
    assert!(value.get("agents").is_none());
    write(
        &root,
        OWN,
        r#"{"agents": {"plan": {"disabled": true}, "build": {"disabled": true}}}"#,
    );
    assert!(nobody(&json!({})).get("agents").is_none());
    // The variable is read last.
    let on = nobody(&json!({"agents": {"plan": {}}}));
    assert_eq!(on["agents"]["plan"]["permissions"], plan(&root, &[]));
    let (_, asked) = given(&root, None, FolderSettings::NotAsked, Some(ASK));
    assert_eq!(asked["agents"]["plan"], json!({"disabled": true}));
    // The one agent that `ask` needs.
    assert_eq!(asked["agents"]["build"], json!({"permissions": rules()}));
}

/// The settings below home are dropped with the project, and what they forbid with them.
#[test]
fn without_the_folder_what_is_forbidden_below_home_stays() {
    let given_below_home = |home: &str, variable: Option<&str>| -> Value {
        let (_keep, root) = root();
        write(
            &root,
            OWN,
            r#"{"permission":{"bash":"deny","edit":"allow"}}"#,
        );
        write(&root, "home/.opencode/opencode.json", home);
        let folder = root.join("home/p");
        fs::create_dir_all(&folder).expect("folder");
        let var = |name: &str| variable.filter(|_| name == CONTENT).map(OsString::from);
        let variables = environment_in(
            &root.join("etc"),
            &Place {
                folder: &folder,
                home: &root.join("home"),
                var: &var,
                command: "opencode",
            },
            &Open {
                trust: FolderSettings::Without,
                ..Open::default()
            },
        )
        .expect("holds");
        serde_json::from_str(&variables[2].1).expect("JSON")
    };
    let denying = r#"{"permission":{"bash":{"git *":"allow"},"webfetch":"deny"},
        "agents":{"build":{"permissions":[{"action":"read","resource":"x","effect":"deny"}]}}}"#;
    let kept = [
        deny("shell", "*"),
        ask_of("shell", "git *"),
        deny("webfetch", "*"),
    ];
    let build = with(json!(kept), &[deny("read", "x")]);
    assert_eq!(
        given_below_home(denying, None),
        json!({"permissions": kept, "agents": {"build": {"permissions": build}}})
    );
    // A user's `ask` is stricter than what stays without the folder.
    let asking = r#"{"permission":{"read":"ask","edit":"allow"}}"#;
    let asked = [deny("shell", "*"), ask_of("read", "*")];
    assert_eq!(
        given_below_home(asking, None),
        json!({"permissions": asked})
    );
    // The variable's own rules stay in front, in the new form.
    let variable = r#"{"permission":{"read":"ask"}}"#;
    let value = given_below_home(r#"{"permission":{"webfetch":"deny"}}"#, Some(variable));
    assert_eq!(
        value,
        json!({"permissions": [
            ask_of("read", "*"), deny("shell", "*"), deny("webfetch", "*"), ask_of("read", "*")
        ]})
    );
    // Nothing stricter below home, nothing to add.
    assert_eq!(
        given_below_home(r#"{"permission":{"bash":"allow"}}"#, None),
        json!({})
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

/// Our rules allow reading and searching, so a user's `ask` for them has to follow.
#[test]
fn what_the_user_wants_asked_stays_asked() {
    let top = |own: &str| {
        let (_keep, root) = root();
        write(&root, OWN, own);
        let (_, value) = given(&root, None, FolderSettings::NotAsked, Some(ASK));
        let all = value["permissions"].as_array().expect("list");
        Value::Array(all[rules().as_array().expect("list").len()..].to_vec())
    };
    assert_eq!(
        top(r#"{"permission":{"read":"ask","grep":"allow"}}"#),
        json!([ask_of("read", "*")])
    );
    assert_eq!(
        top(r#"{"permission":{"*":{"secrets/*":"ask","docs/*":"allow"}}}"#),
        json!([ask_of("*", "secrets/*")])
    );
    assert_eq!(
        top(
            r#"{"permissions":[{"action":"glob","resource":"a","effect":"ask"},
            {"action":"glob","resource":"a","effect":"allow"},
            {"action":"glob","resource":"b","effect":"deny"},
            {"action":"glob","resource":"c","effect":"allow"}]}"#
        ),
        json!([ask_of("glob", "a"), deny("glob", "b"), ask_of("glob", "c")])
    );
}
