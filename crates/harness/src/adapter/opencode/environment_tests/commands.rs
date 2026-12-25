//! What the profile's command leaves of what Devbox could give.

use super::super::environment::environment_in;
use super::super::trust::{COMMAND, EMPTY, OWN_VARIABLE};
use super::super::{ASK, permissions_in, trust_files};
use super::{CONTENT, OWN, RULED, policies, root, run, write};
use crate::adapter::{FolderSettings, Open, Place, TrustFiles};
use serde_json::{Value, json};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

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

/// The sentence for the user and whether anything can be chosen, which have to agree.
fn told(root: &Path, command: &str) -> Option<String> {
    let place = Place {
        folder: &root.join("up/p"),
        home: &root.join("home"),
        var: &|_| None,
        command,
    };
    let TrustFiles { without, note, .. } = trust_files(&place).expect("readable");
    assert_eq!(without, note.is_none(), "{command}");
    let choices = permissions_in(&root.join("etc"), FolderSettings::NotAsked, command);
    assert_eq!(choices.len(), usize::from(without), "{command}");
    for (trust, chosen) in [
        (FolderSettings::NotAsked, Some(ASK)),
        (FolderSettings::Without, None),
    ] {
        match run(root, command, None, trust, chosen) {
            Ok(_) => assert!(without, "{command}"),
            Err(error) => {
                assert!(!without, "{command}");
                assert_eq!(error.kind(), ErrorKind::InvalidInput, "{command}");
            }
        }
    }
    note
}

#[test]
fn opencode_itself_is_a_plain_command() {
    let (_keep, root) = root();
    write(&root, OWN, RULED);
    for command in [
        "opencode",
        " opencode ",
        "opencode --port 0",
        "opencode --log-level \"INFO\"",
        "opencode HOME=/x --unset HOME -i",
        "./opencode",
        "/usr/local/bin/opencode",
        "~/.opencode/bin/opencode",
        // Reading a variable moves nothing.
        "$HOME/.opencode/bin/opencode",
        "${HOME}/bin/opencode",
        "PATH=$HOME/bin:${PATH} opencode",
        "XDG_DATA_HOME=/d CODEX_HOME=/c opencode",
        "env FOO=1 opencode -i",
        "A=1 /usr/bin/env FOO=1 BAR= opencode",
    ] {
        assert_eq!(told(&root, command), None, "{command}");
        let variables = run(&root, command, None, FolderSettings::NotAsked, None).expect("holds");
        assert!(variables.is_empty(), "{command}");
    }
}

/// Any other command may make OpenCode read files that are not looked at here, or drop our
/// variables. A rule of ours would come after those files' and could lift theirs, so only the
/// policies are given: if they arrive they ask without lifting a denial.
#[test]
fn any_other_command_gets_only_the_policies_and_no_choice() {
    let (_keep, root) = root();
    write(&root, OWN, RULED);
    for command in [
        // Other settings.
        "OPENCODE_CONFIG=/other.json opencode",
        "env OPENCODE_CONFIG_DIR=/other opencode",
        "sh -c 'export XDG_CONFIG_HOME=/other; opencode'",
        "HOME=/other opencode",
        "HOME+=/other opencode",
        "HOME+=/x/opencode opencode",
        "XDG_CONFIG_HOME+=/x/opencode opencode",
        "export HOME=/other; $HOME/bin/opencode",
        "unset HOME; opencode",
        "env -u XDG_CONFIG_HOME opencode",
        "env -uHOME opencode",
        "env --unset=OPENCODE_CONFIG_DIR opencode",
        // An option of `env`, whatever it is.
        "env -u XDG_DATA_HOME FOO=1 opencode",
        "env -C /x opencode",
        "env -S 'opencode'",
        "env -C \"/my dir\" -i opencode",
        // Something else starts it, or something else is started.
        "\\env -i opencode",
        "sudo opencode",
        "sudo -u dev opencode",
        "exec -c opencode",
        "command opencode",
        "docker exec box opencode",
        "npx opencode",
        "bash -lc opencode",
        "./run-opencode",
        "opencode.sh",
        "/opt/opencode/run",
        "venv -i opencode",
        "",
        // The program's name is not written out.
        "\"opencode\"",
        "\"$HOME\"/bin/opencode",
        "open\"code\"",
        "$OPENCODE",
        "$(which opencode)",
        "`which opencode`",
        "$XDG_CONFIG_HOME/opencode",
        "$HOMEBREW_PREFIX/bin/opencode",
        "${HOME}x/opencode",
        // More than one command, or words that only look like one.
        "unset CODEX_HOME; opencode",
        "opencode; HOME=/other opencode",
        "opencode\nenv -i opencode",
        "opencode && other",
        "opencode | tee log",
        "opencode \\",
        "FOO=\"a opencode b\" other",
        "FOO='1' opencode",
        // `env` gets more words where what it reads has a space.
        "env FOO=$FOO opencode",
        // Here our variables do arrive.
        "env -i true; opencode",
        "env FOO=1 sh -i -c opencode",
        "FOO=\"a env -i opencode b\" opencode",
    ] {
        for trust in [FolderSettings::NotAsked, FolderSettings::Use] {
            assert_eq!(
                content_for(&root, command, None, trust),
                json!({"policies": policies()}),
                "{command}"
            );
        }
        let own =
            r#"{"model":"m","permissions":[{"action":"shell","resource":"*","effect":"deny"}]}"#;
        let mut expected: Value = serde_json::from_str(own).expect("JSON");
        expected["policies"] = policies();
        assert_eq!(
            content_for(&root, command, Some(own), FolderSettings::NotAsked),
            expected,
            "{command}"
        );
        assert_eq!(told(&root, command).as_deref(), Some(COMMAND), "{command}");
    }
}

/// What the settings allow is not asked for there: with the content set by the command nothing of
/// ours counts, and with the project left out by it only where the settings say nothing.
#[test]
fn a_command_that_sets_our_variables_promises_no_more_asking() {
    assert_ne!(OWN_VARIABLE, COMMAND);
    for stated in [false, true] {
        let (_keep, root) = root();
        if stated {
            write(&root, OWN, RULED);
        }
        for (command, content) in [
            ("OPENCODE_CONFIG_CONTENT={} opencode", true),
            // What is quoted ends the look at the command.
            (
                "OPENCODE_CONFIG_CONTENT='{\"model\": \"m\"}' opencode",
                true,
            ),
            ("export OPENCODE_CONFIG_CONTENT={}; opencode", true),
            ("OPENCODE_CONFIG_CONTENT={} sudo -E opencode", true),
            ("OPENCODE_DISABLE_PROJECT_CONFIG=1 opencode", false),
            ("OPENCODE_CONFIG_PROJECT_DISABLE='1' opencode", false),
        ] {
            let told = told(&root, command);
            assert_eq!(told.as_deref(), Some(OWN_VARIABLE), "{command}");
            let given = run(&root, command, None, FolderSettings::NotAsked, None).expect("holds");
            if content {
                assert_eq!(given, [], "{command}");
            }
        }
        let emptied = told(&root, "env -i OPENCODE_CONFIG_CONTENT={} opencode");
        assert_eq!(emptied.as_deref(), Some(EMPTY));
    }
}

/// Nothing we give reaches OpenCode, so nothing is given, and the user is told.
#[test]
fn a_command_that_empties_the_environment_gets_nothing() {
    let (_keep, root) = root();
    for command in [
        "env -i opencode",
        "env - opencode",
        "env --ignore-environment opencode",
        "/usr/bin/env -C /x -i opencode",
        "env --chdir /x -i FOO=1 opencode",
        "env -a name -i opencode",
        "env -u HOME -i opencode",
        "env -i HOME=$HOME PATH=${PATH} opencode",
        "FOO=1 env -i ~/.opencode/bin/opencode --port 0",
    ] {
        for trust in [FolderSettings::NotAsked, FolderSettings::Use] {
            let given = run(&root, command, None, trust, None).expect("holds");
            assert_eq!(given, [], "{command}");
        }
        assert_eq!(told(&root, command).as_deref(), Some(EMPTY), "{command}");
    }
}

/// The content of what `command` is given, which is all it gets, without anything being chosen.
fn content_for(root: &Path, command: &str, own: Option<&str>, trust: FolderSettings) -> Value {
    let variables = run(root, command, own, trust, None).expect("holds");
    assert_eq!(variables.len(), 1, "{command}");
    assert_eq!(variables[0].0, CONTENT, "{command}");
    serde_json::from_str(&variables[0].1).expect("JSON")
}
