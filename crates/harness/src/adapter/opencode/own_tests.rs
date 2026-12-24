use super::own::says_what_is_asked;
use crate::adapter::{FolderSettings, Open, Place};
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const ASKS: &str = r#"{"permissions":[{"action":"shell","resource":"*","effect":"ask"}]}"#;

fn write(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, text).expect("file");
}

fn root() -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().expect("folder");
    let root = fs::canonicalize(folder.path()).expect("real path");
    (folder, root)
}

/// The folder is `home/p`, or `outside`. Variables are given as paths below `root` or as text.
fn says(
    root: &Path,
    folder: &str,
    trust: FolderSettings,
    shown: &[&str],
    variables: &[(&str, &str)],
) -> bool {
    let var = |name: &str| -> Option<OsString> {
        variables
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| {
                if name == "OPENCODE_CONFIG_CONTENT" {
                    OsString::from(value)
                } else {
                    root.join(value).into_os_string()
                }
            })
    };
    let folder = root.join(folder);
    fs::create_dir_all(&folder).expect("folder");
    let open = Open {
        trust,
        shown: shown.iter().map(|file| root.join(file)).collect(),
        ..Open::default()
    };
    says_what_is_asked(
        &root.join("etc"),
        &Place {
            folder: &folder,
            home: &root.join("home"),
            var: &var,
            command: "opencode",
        },
        &open,
    )
}

/// One file with a rule, then whether it counts from `home/p`.
fn counts(file: &str, trust: FolderSettings, variables: &[(&str, &str)]) -> bool {
    let (_keep, root) = root();
    write(&root, file, ASKS);
    says(&root, "home/p", trust, &[], variables)
}

#[test]
fn a_rule_counts_wherever_opencode_reads_it() {
    let not_asked = FolderSettings::NotAsked;
    let (_keep, empty) = root();
    assert!(!says(&empty, "home/p", not_asked, &[], &[]));
    assert!(says(
        &empty,
        "home/p",
        not_asked,
        &[],
        &[("OPENCODE_CONFIG_CONTENT", r#"{"permission":"allow"}"#)]
    ));
    assert!(counts(
        "own.json",
        not_asked,
        &[("OPENCODE_CONFIG", "own.json")]
    ));
    for file in ["dir/opencode.json", "dir/opencode.jsonc"] {
        assert!(counts(file, not_asked, &[("OPENCODE_CONFIG_DIR", "dir")]));
    }
    assert!(counts(
        "xdg/opencode/opencode.json",
        not_asked,
        &[("XDG_CONFIG_HOME", "xdg")]
    ));
    assert!(!counts(
        "xdg/opencode/opencode.json",
        not_asked,
        &[("XDG_CONFIG_HOME", "xdg"), ("OPENCODE_CONFIG_DIR", "dir")]
    ));
    for file in [
        "home/.config/opencode/opencode.json",
        "home/.config/opencode/opencode.jsonc",
        "home/opencode.json",
        "home/opencode.jsonc",
        "home/.opencode/opencode.json",
        "home/.opencode/opencode.jsonc",
    ] {
        assert!(counts(file, not_asked, &[]), "{file}");
    }
    assert!(!counts("home/.config/opencode/config.json", not_asked, &[]));
    assert!(!counts("home/opencode.json", FolderSettings::Without, &[]));

    let (_keep, root) = root();
    write(&root, "home/opencode.json", ASKS);
    assert!(!says(&root, "outside", not_asked, &[], &[]));
    write(&root, "outside/.opencode/opencode.json", ASKS);
    let shown = ["outside/.opencode/opencode.json"];
    assert!(says(&root, "outside", FolderSettings::Use, &shown, &[]));
    assert!(!says(
        &root,
        "outside",
        FolderSettings::Without,
        &shown,
        &[]
    ));
    // A plugin that happens to have the name is no settings file.
    write(&root, "outside/.opencode/plugin/opencode.json", ASKS);
    let plugin = ["outside/.opencode/plugin/opencode.json"];
    assert!(!says(&root, "outside", FolderSettings::Use, &plugin, &[]));
    // A folder of the project may be called like one of them.
    write(&root, "tools/opencode.json", ASKS);
    let own = ["tools/opencode.json"];
    assert!(says(&root, "tools", FolderSettings::Use, &own, &[]));
    assert!(!says(
        &root,
        "outside",
        not_asked,
        &[],
        &[(
            "OPENCODE_CONFIG_CONTENT",
            r#"{"agents":{"build":{"permission":"ask"}}}"#
        )]
    ));
}

#[test]
fn a_file_the_tool_may_see_otherwise_decides_nothing() {
    let (_keep, root) = root();
    write(&root, "home/p/real.json", ASKS);
    symlink(
        "/proc/self/cwd/real.json",
        root.join("home/p/opencode.json"),
    )
    .expect("link");
    let shown = ["home/p/opencode.json"];
    assert!(!says(&root, "home/p", FolderSettings::Use, &shown, &[]));
}

#[test]
fn comments_and_commas_are_read_over() {
    let read = |text: &str| {
        let (_keep, root) = root();
        write(&root, "own.json", text);
        let variables = [("OPENCODE_CONFIG", "own.json")];
        says(&root, "home/p", FolderSettings::NotAsked, &[], &variables)
    };
    assert!(read(
        "{/* a */ \"a\": \"// \\\"permissions\\\"\", // b\n\"permission\": {\"bash\": \"ask\",},}"
    ));
    assert!(!read(
        "{\"a\": 1 /* \"permission\": \"ask\" */ // \"permission\": \"ask\"\n}"
    ));
    assert!(!read("{\"permission\": \"ask\""));
    assert!(!read("{\"permission\": \"ask\"} /* never closed"));
    assert!(!read("[{\"permission\": \"ask\"}]"));
    let large = format!(
        "{{\"permission\": \"ask\", \"a\": \"{}\"}}",
        "x".repeat(1 << 20)
    );
    assert!(!read(&large));
}

/// What OpenCode throws away says nothing, and then it would run everything unasked.
#[test]
fn only_a_rule_opencode_keeps_counts() {
    let read = |text: &str| {
        let (_keep, root) = root();
        let variables = [("OPENCODE_CONFIG_CONTENT", text)];
        says(&root, "home/p", FolderSettings::NotAsked, &[], &variables)
    };
    for kept in [
        r#"{"permissions":[{"action":"shell","resource":"*","effect":"deny"}]}"#,
        r#"{"permission":"deny"}"#,
        r#"{"permission":{"bash":"ask","edit":{"*":"deny","a":"allow"}}}"#,
    ] {
        assert!(read(kept), "{kept}");
    }
    for thrown in [
        r#"{"permissions":[]}"#,
        r#"{"permissions":{"bash":"ask"}}"#,
        r#"{"permissions":"ask"}"#,
        r#"{"permissions":[{"action":"shell","effect":"ask"}]}"#,
        r#"{"permissions":[{"action":"shell","resource":"*","effect":"never"}]}"#,
        r#"{"permissions":[{"action":"*","resource":"*","effect":"ask"},{"action":1}]}"#,
        r#"{"permission":null}"#,
        r#"{"permission":{}}"#,
        r#"{"permission":"never"}"#,
        r#"{"permission":["ask"]}"#,
        r#"{"permission":{"bash":true}}"#,
        r#"{"permission":{"bash":{"*":1}}}"#,
    ] {
        assert!(!read(thrown), "{thrown}");
    }
}

#[test]
fn a_file_of_the_system_counts() {
    let (_keep, root) = root();
    write(&root, "etc/opencode.jsonc", ASKS);
    assert!(says(&root, "home/p", FolderSettings::NotAsked, &[], &[]));
}
