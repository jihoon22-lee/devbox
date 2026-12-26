use super::{ASK, environment, permissions, trust_files};
use crate::adapter::{FolderSettings, Open, Place};
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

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

fn no_variable(_: &str) -> Option<OsString> {
    None
}

/// The found files of `folder` below `root`, relative to it. What the PC has above the root is
/// not this test's.
fn found_from(root: &Path, folder: &str, home: &Path) -> Vec<String> {
    let folder = root.join(folder);
    let place = Place {
        folder: &folder,
        home,
        var: &no_variable,
        command: "opencode",
    };
    let trust = trust_files(&place).expect("readable");
    assert!(trust.without);
    assert!(trust.files.is_sorted(), "in path order");
    trust
        .files
        .iter()
        .filter_map(|file| file.strip_prefix(root).ok())
        .map(|file| file.to_str().expect("UTF-8").to_owned())
        .collect()
}

fn found(root: &Path, folder: &str) -> Vec<String> {
    found_from(root, folder, &root.join("home"))
}

#[test]
fn every_level_up_to_the_root_is_searched() {
    let (_keep, root) = root();
    write(&root, "up/opencode.json", "{}");
    write(&root, "up/repo/.git/HEAD", "ref: refs/heads/main\n");
    write(&root, "up/repo/sub/.opencode/plugin/x.js", "");
    assert_eq!(
        found(&root, "up/repo/sub"),
        ["up/opencode.json", "up/repo/sub/.opencode/plugin/x.js"]
    );
}

#[test]
fn each_kind_of_file_is_found() {
    let (_keep, root) = root();
    let found_names = [
        ".opencode/agent/a.md",
        ".opencode/agents/a.md",
        ".opencode/command/a.md",
        ".opencode/command/team",
        ".opencode/commands/a.md",
        ".opencode/mode/a.md",
        ".opencode/modes/a.md",
        ".opencode/opencode.json",
        ".opencode/opencode.jsonc",
        ".opencode/package.json",
        ".opencode/plugin/a.js",
        ".opencode/plugins/a.js",
        ".opencode/tool/a.ts",
        ".opencode/tools/a.ts",
        "opencode.json",
        "opencode.jsonc",
    ];
    for name in found_names {
        if name.ends_with("team") {
            write(&root, &format!("p/{name}/inner.md"), "");
        } else {
            write(&root, &format!("p/{name}"), "");
        }
    }
    for name in [
        "AGENTS.md",
        ".opencode/skills/x/SKILL.md",
        ".opencode/node_modules/m/index.js",
        ".env",
        ".mcp.json",
        ".claude/settings.json",
    ] {
        write(&root, &format!("p/{name}"), "");
    }
    let expected: Vec<String> = found_names.iter().map(|name| format!("p/{name}")).collect();
    assert_eq!(found(&root, "p"), expected);
}

#[test]
fn links_count_as_what_they_point_to() {
    let (_keep, root) = root();
    write(&root, "elsewhere/own/plugin/x.js", "");
    write(&root, "elsewhere/settings.json", "{}");
    fs::create_dir_all(root.join("p")).expect("folder");
    symlink(root.join("elsewhere/own"), root.join("p/.opencode")).expect("link");
    symlink(
        root.join("elsewhere/settings.json"),
        root.join("p/opencode.json"),
    )
    .expect("link");
    assert_eq!(
        found(&root, "p"),
        ["p/.opencode/plugin/x.js", "p/opencode.json"]
    );
}

/// Where such a link leads for the tool cannot be told from here.
#[test]
fn a_link_that_cannot_be_followed_counts_under_its_own_name() {
    let (_keep, root) = root();
    fs::create_dir_all(root.join("proc")).expect("folder");
    fs::create_dir_all(root.join("dangling/.opencode/plugin")).expect("folders");
    symlink("/proc/self/cwd", root.join("proc/.opencode")).expect("link");
    symlink(root.join("gone"), root.join("dangling/opencode.json")).expect("link");
    symlink("gone", root.join("dangling/.opencode/plugin/x.js")).expect("link");
    symlink("gone", root.join("dangling/.opencode/command")).expect("link");
    assert_eq!(found(&root, "proc"), ["proc/.opencode"]);
    assert_eq!(
        found(&root, "dangling"),
        [
            "dangling/.opencode/command",
            "dangling/.opencode/plugin/x.js",
            "dangling/opencode.json",
        ]
    );
}

#[test]
fn the_users_own_level_is_left_out() {
    let (_keep, root) = root();
    write(&root, "home/opencode.json", "{}");
    write(&root, "home/.opencode/plugin/x.js", "");
    write(&root, "home/p/opencode.json", "{}");
    symlink(root.join("home"), root.join("linked")).expect("link");
    for home in ["home", "linked"] {
        assert_eq!(
            found_from(&root, "home/p", &root.join(home)),
            ["home/p/opencode.json"],
            "{home}"
        );
    }
}

#[test]
fn a_folder_that_cannot_be_read_is_an_error() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let (_keep, root) = root();
    let closed = root.join("p/.opencode/plugin");
    fs::create_dir_all(&closed).expect("folders");
    let mode = |mode| fs::set_permissions(&closed, fs::Permissions::from_mode(mode));
    mode(0o000).expect("closed");
    let folder = root.join("p");
    let result = trust_files(&Place {
        folder: &folder,
        home: &root.join("home"),
        var: &no_variable,
        command: "opencode",
    });
    mode(0o700).expect("opened again");
    assert_eq!(
        result.map_err(|error| error.kind()),
        Err(ErrorKind::PermissionDenied)
    );
}

#[test]
fn asking_is_offered_unless_the_folder_decides() {
    for trust in [FolderSettings::NotAsked, FolderSettings::Without] {
        let choices = permissions(trust, "opencode");
        let shown: Vec<(&str, &str)> = choices
            .iter()
            .map(|choice| (choice.value.as_str(), choice.label.as_str()))
            .collect();
        assert_eq!(shown, [(ASK, "실행 전에 묻기")]);
        assert_eq!(
            choices[0].note,
            "폴더 안의 파일을 읽고 찾는 것 말고는 모두 먼저 묻습니다. 이 폴더와 위 폴더의 OpenCode 설정은 쓰지 않습니다. OpenCode에서 항상 허용하기로 저장한 것과 내가 만든 에이전트에 따로 허용해 둔 것은 묻지 않을 수 있습니다. 내가 만든 에이전트로 하던 대화는 build 에이전트로 바뀝니다."
        );
    }
    assert!(permissions(FolderSettings::Use, "opencode").is_empty());
}

#[test]
fn a_command_that_sets_the_same_variable_takes_the_choice_away() {
    let (_keep, root) = root();
    for command in [
        "OPENCODE_CONFIG_CONTENT='{}' opencode",
        "env OPENCODE_DISABLE_PROJECT_CONFIG=0 opencode",
        "OPENCODE_CONFIG_PROJECT_DISABLE=0 opencode",
        "HOME=/other opencode",
        "env -i opencode",
    ] {
        let place = Place {
            folder: &root,
            home: &root.join("home"),
            var: &no_variable,
            command,
        };
        assert!(!trust_files(&place).expect("readable").without, "{command}");
        assert!(permissions(FolderSettings::NotAsked, command).is_empty());
        let mut open = Open::default();
        open.settings.permission = Some(ASK.into());
        let error = environment(&place, &open).expect_err("cannot hold");
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{command}");
    }
}

#[test]
fn redirected_files_are_checked_each_time() {
    let (_keep, root) = root();
    let folder = root.join("repo/sub");
    fs::create_dir_all(&folder).expect("test fixture");
    write(&root, "repo/.git/HEAD", "ref: refs/heads/main");
    write(&root, "repo/sub/ignored", "{}");
    let var = |name: &str| match name {
        "OPENCODE_CONFIG" => Some("ignored".into()),
        "OPENCODE_CONFIG_DIR" => Some("../custom".into()),
        _ => None,
    };
    let place = Place {
        folder: &folder,
        home: &root,
        var: &var,
        command: "env OPENCODE_CONFIG='my file' opencode",
    };
    let scan = || trust_files(&place).expect("test fixture").files;
    assert!(scan().is_empty());
    write(&folder, "my file", "{}");
    assert_eq!(scan(), [folder.join("my file")]);
    write(&root, "repo/custom/plugin/x.js", "");
    assert_eq!(
        scan(),
        [root.join("repo/custom/plugin/x.js"), folder.join("my file")]
    );
}

#[test]
fn redirects_follow_links_and_reject_an_uncertain_destination() {
    let (_keep, root) = root();
    write(&root, "repo/custom/opencode.json", "{}");
    write(&root, "external/own.json", "{}");
    symlink(root.join("repo/custom"), root.join("external/link")).expect("test fixture");
    symlink("/proc/self/cwd", root.join("external/process")).expect("test fixture");
    let scan = |command| {
        trust_files(&Place {
            folder: &root.join("repo"),
            home: &root.join("external"),
            command,
            var: &no_variable,
        })
    };
    let files = scan("OPENCODE_CONFIG_DIR=$HOME/link OPENCODE_CONFIG=$HOME/own.json opencode")
        .expect("test fixture");
    assert_eq!(files.files, [root.join("repo/custom/opencode.json")]);
    assert!(!files.without);
    assert_eq!(
        scan("OPENCODE_CONFIG_DIR=$HOME/process opencode")
            .expect_err("unsafe path")
            .kind(),
        ErrorKind::InvalidInput
    );
}
