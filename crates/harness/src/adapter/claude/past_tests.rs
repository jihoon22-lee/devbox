use super::Claude;
use super::config_folder;
use super::past::{linked, project_name, read, recall};
use crate::adapter::{Conversation, Importing, Kept, Open, PastRefusal, Place, Tool};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const ID: &str = "11111111-2222-4333-8444-555555555555";
const FIRST: &str = "00000001-0000-4000-8000-000000000001";
const SECOND: &str = "00000002-0000-4000-8000-000000000002";
const NINTH: &str = "00000009-0000-4000-8000-000000000009";

fn write(file: &Path, text: &str) {
    fs::create_dir_all(file.parent().expect("parent")).expect("folders");
    fs::write(file, text).expect("file");
}

fn journal(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/claude/2.1.357/journal")
        .join(format!("{name}.jsonl"));
    fs::read_to_string(path).expect("fixture")
}

fn open(id: &str, used: bool, unsettled: &[&str]) -> Open {
    Open {
        conversation: Some(Conversation {
            id: id.into(),
            used,
        }),
        unsettled: unsettled.iter().map(|&id| id.to_owned()).collect(),
        ..Open::default()
    }
}

fn used(open: &Open) -> bool {
    open.conversation.as_ref().expect("a conversation").used
}

fn recalled(open: &mut Open, home: &Path, config: Option<&Path>) -> std::io::Result<()> {
    let var = |name: &str| -> Option<OsString> {
        (name == "CLAUDE_CONFIG_DIR")
            .then(|| config.map(|config| config.as_os_str().to_owned()))
            .flatten()
    };
    let place = Place {
        folder: &home.join("work"),
        home,
        var: &var,
        command: "claude",
    };
    recall(open, &place)
}

/// A temporary HOME and a `CLAUDE_CONFIG_DIR` beside it.
fn folders() -> (TempDir, PathBuf, PathBuf) {
    let folder = tempfile::tempdir().expect("folder");
    let home = folder.path().join("home");
    let config = folder.path().join("config");
    (folder, home, config)
}

fn history(config: &Path, project: &str) -> PathBuf {
    config
        .join("projects")
        .join(project)
        .join(format!("{ID}.jsonl"))
}

#[test]
fn a_history_file_means_the_conversation_was_used() {
    let (_keep, home, config) = folders();
    let used_after = |before: bool, config_var: Option<&Path>| {
        let mut open = open(ID, before, &[]);
        recalled(&mut open, &home, config_var).expect("readable");
        used(&open)
    };
    fs::create_dir_all(config.join("projects/one")).expect("folder");
    // A folder of that name is not a history.
    fs::create_dir_all(history(&config, "one")).expect("folder");
    assert!(!used_after(false, Some(&config)));
    assert!(used_after(true, Some(&config)));
    write(&history(&config, "two"), "");
    assert!(used_after(false, Some(&config)));
    assert!(used_after(true, Some(&config)));

    assert!(!used_after(false, None));
    write(&history(&home.join(".claude"), "p"), "");
    assert!(used_after(false, None));
}

#[test]
fn a_record_is_gone_only_after_every_folder_was_looked_at() {
    let (_keep, home, config) = folders();
    let kept = |id: &str| {
        let var = |name: &str| (name == "CLAUDE_CONFIG_DIR").then(|| config.as_os_str().to_owned());
        let place = Place {
            folder: &home.join("work"),
            home: &home,
            var: &var,
            command: "claude",
        };
        let conversation = Conversation {
            id: id.into(),
            used: true,
        };
        Claude.kept(&conversation, &place)
    };
    assert_eq!(kept(ID), Kept::Gone, "no history at all");
    fs::create_dir_all(history(&config, "one")).expect("folder");
    assert_eq!(kept(ID), Kept::Gone);
    let file = history(&config, "two");
    // Not JSON: nothing of it is read.
    write(&file, "{");
    assert_eq!(kept(ID), Kept::Yes(Some(file.clone())));
    assert_eq!(kept("../x"), Kept::Unknown);
    fs::remove_file(&file).expect("owned file");
    let projects = config.join("projects");
    fs::remove_dir_all(&projects).expect("owned folder");
    std::os::unix::fs::symlink(&projects, &projects).expect("link");
    assert_eq!(kept(ID), Kept::Unknown, "not readable");
}

#[test]
fn a_folder_is_named_by_its_letters_and_digits() {
    for (folder, name) in [
        (
            "/home/u/projects/app-agents/x",
            "-home-u-projects-app-agents-x",
        ),
        ("/home/u/.dot/\u{ac00}\u{ac01}_1", "-home-u--dot----1"),
        // These two cannot be told apart.
        ("/a-b", "-a-b"),
        ("/a/b", "-a-b"),
    ] {
        assert_eq!(project_name(folder), name);
    }
}

#[test]
fn a_conversation_is_linked_in_its_own_folder_alone() {
    assert_eq!(Claude.importing(), Importing::ById);
    let (_keep, home, config) = folders();
    let linked = |id: &str, folder: &str| {
        let var = |name: &str| (name == "CLAUDE_CONFIG_DIR").then(|| config.as_os_str().to_owned());
        let place = Place {
            folder: Path::new(folder),
            home: &home,
            var: &var,
            command: "claude",
        };
        linked(id, &place)
    };
    assert_eq!(
        linked(ID, "/w/.a"),
        Err(PastRefusal::NotFound),
        "no history at all"
    );
    // The one that is found first is of another folder.
    for name in ["-other", "-w--a", "-zz"] {
        write(&history(&config, name), "{");
    }
    assert_eq!(linked(ID, "/w/.a"), Ok(()));
    assert_eq!(linked(ID, "/w/a"), Err(PastRefusal::OtherFolder));
    assert_eq!(linked(FIRST, "/w/.a"), Err(PastRefusal::NotFound));
    assert_eq!(linked(&ID[..8], "/w/.a"), Err(PastRefusal::Failed));
    let projects = config.join("projects");
    let local = history(&config, "-w--a");
    let other = history(&config, "-other");
    fs::remove_file(&local).expect("owned transcript");
    std::os::unix::fs::symlink(&other, &local).expect("linked transcript");
    assert!(linked(ID, "/w/.a").is_err());
    fs::remove_dir_all(local.parent().expect("project")).expect("owned project");
    std::os::unix::fs::symlink(projects.join("-other"), projects.join("-w--a"))
        .expect("linked project");
    assert!(linked(ID, "/w/.a").is_err());
    fs::remove_dir_all(&projects).expect("owned folder");
    std::os::unix::fs::symlink(&projects, &projects).expect("link");
    assert_eq!(
        linked(ID, "/w/.a"),
        Err(PastRefusal::Failed),
        "not readable"
    );
}

#[test]
fn only_what_entered_the_conversation_is_confirmed() {
    let cancelled = "b2b1804b-d36e-4c89-909b-0eca538e27ac";
    let kept = "aa912b0d-5c3b-4956-b4df-7d954e95df3f";
    for (name, asked, found) in [
        ("steer", vec![SECOND, NINTH, FIRST], vec![SECOND, FIRST]),
        ("killed", vec![SECOND, NINTH], vec![SECOND]),
        ("cancelled", vec![cancelled, kept], vec![kept]),
    ] {
        let (_keep, home, config) = folders();
        write(&history(&config, "p"), &journal(name));
        let mut open = open(ID, false, &asked);
        recalled(&mut open, &home, Some(&config)).expect("readable");
        assert_eq!(open.unsettled, found, "{name}");
        assert!(used(&open), "{name}");
    }
}

#[test]
fn what_cannot_be_looked_up_stays_unconfirmed() {
    let (_keep, home, config) = folders();
    write(&history(&config, "p"), &journal("killed"));
    for (id, config) in [(ID, Path::new("rel")), ("../x", config.as_path())] {
        for before in [false, true] {
            let mut open = open(id, before, &[SECOND]);
            let error = recalled(&mut open, &home, Some(config)).expect_err("not looked up");
            assert_eq!(error.kind(), ErrorKind::InvalidInput);
            assert_eq!(open.unsettled, Vec::<String>::new());
            assert_eq!(used(&open), before);
        }
    }
    let mut new = Open {
        conversation: None,
        ..open(ID, false, &[SECOND])
    };
    recalled(&mut new, &home, Some(&config)).expect("nothing to look up");
    assert_eq!(new.unsettled, Vec::<String>::new());
}

#[test]
fn the_profile_can_name_another_config_folder() {
    let home = Path::new("/h");
    let folder = |command: &str, variable: Option<&str>| {
        let var = |name: &str| -> Option<OsString> {
            (name == "CLAUDE_CONFIG_DIR")
                .then(|| variable.map(OsString::from))
                .flatten()
        };
        let place = Place {
            folder: Path::new("/w"),
            home,
            var: &var,
            command,
        };
        config_folder(&place)
    };
    for (command, expected) in [
        ("CLAUDE_CONFIG_DIR=/a/b claude", "/a/b"),
        ("CLAUDE_CONFIG_DIR=~/w claude --model x", "/h/w"),
        ("env CLAUDE_CONFIG_DIR=\"$HOME/w\" claude", "/h/w"),
        ("CLAUDE_CONFIG_DIR=${HOME}/w claude", "/h/w"),
        ("CLAUDE_CONFIG_DIR='/a b/c' claude", "/a b/c"),
        ("CLAUDE_CONFIG_DIR=/a CLAUDE_CONFIG_DIR=/b; claude", "/b"),
    ] {
        for variable in [None, Some("/v")] {
            assert_eq!(
                folder(command, variable),
                Some(expected.into()),
                "{command}"
            );
        }
    }
    for command in ["claude", "MY_CLAUDE_CONFIG_DIR=/x claude"] {
        assert_eq!(folder(command, Some("/v")), Some("/v".into()), "{command}");
        assert_eq!(
            folder(command, None),
            Some("/h/.claude".into()),
            "{command}"
        );
    }
    for command in [
        "CLAUDE_CONFIG_DIR=$(pwd)/x claude",
        "CLAUDE_CONFIG_DIR='$HOME/x' claude",
        "CLAUDE_CONFIG_DIR=\"~/x\" claude",
        "CLAUDE_CONFIG_DIR=rel claude",
        "CLAUDE_CONFIG_DIR= claude",
    ] {
        assert_eq!(folder(command, Some("/v")), None, "{command}");
    }
    assert_eq!(folder("claude", Some("")), None);
}

#[test]
fn a_long_history_is_read_from_its_end() {
    let folder = tempfile::tempdir().expect("folder");
    let file = folder.path().join("history.jsonl");
    let line = |id: &str, pad: usize| {
        format!(
            "{{\"type\":\"user\",\"uuid\":\"{id}\",\"pad\":\"{}\"}}\n",
            "x".repeat(pad)
        )
    };
    let found = |text: &str, max_read: u64, max_line: usize| {
        write(&file, text);
        let wanted = [FIRST.to_owned(), SECOND.to_owned(), NINTH.to_owned()];
        let mut found = BTreeSet::new();
        read(&file, &wanted, max_read, max_line, &mut found).expect("readable");
        found.into_iter().collect::<Vec<_>>()
    };
    let two = line(FIRST, 200) + &line(SECOND, 0);
    assert_eq!(found(&two, 200, 1000), [SECOND]);
    assert_eq!(found(&two, 1000, 1000), [FIRST, SECOND]);
    assert_eq!(found(&two, 1000, 150), [SECOND]);
    // Cut off while it was written.
    let cut = line(FIRST, 0) + &line(SECOND, 0)[..40];
    assert_eq!(found(&cut, 1000, 1000), [FIRST]);
    let unended = line(FIRST, 0) + line(SECOND, 0).trim_end();
    assert_eq!(found(&unended, 1000, 1000), [FIRST, SECOND]);
}
