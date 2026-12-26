use super::trust::NOTE;
use super::{SKIP, permissions, recall, trust_files};
use crate::adapter::{FolderSettings, Open, Place};
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The layout of the table: `o`, `o/m` and the opened `o/m/x`, each with its hooks.
const HOOKS: [&str; 3] = [
    "o/.agents/hooks.json",
    "o/m/.agents/hooks.json",
    "o/m/x/.agents/hooks.json",
];

fn write(root: &Path, file: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, "").expect("file");
}

fn dir(root: &Path, folder: &str) {
    fs::create_dir_all(root.join(folder)).expect("folders");
}

fn root() -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().expect("folder");
    let root = fs::canonicalize(folder.path()).expect("real path");
    (folder, root)
}

fn layout() -> (TempDir, PathBuf) {
    let (keep, root) = root();
    for file in HOOKS {
        write(&root, file);
    }
    (keep, root)
}

fn text(root: &Path, file: &str, text: &str) {
    write(root, file);
    fs::write(root.join(file), text).expect("file");
}

fn whole_git(root: &Path, level: &str) {
    text(
        root,
        &format!("{level}/.git/HEAD"),
        "ref: refs/heads/main\n",
    );
    dir(root, &format!("{level}/.git/objects"));
    dir(root, &format!("{level}/.git/refs"));
}

fn no_variable(_: &str) -> Option<OsString> {
    None
}

/// The found files of `o/m/x` below `root`, relative to it.
fn found_from(root: &Path, home: &Path) -> Vec<String> {
    let folder = root.join("o/m/x");
    dir(root, "o/m/x");
    let trust = trust_files(&Place {
        folder: &folder,
        home,
        var: &no_variable,
        command: "agy",
    })
    .expect("readable");
    assert!(!trust.without);
    assert!(trust.files.is_sorted(), "in path order");
    trust
        .files
        .iter()
        .filter_map(|file| file.strip_prefix(root).ok())
        .map(|file| file.to_str().expect("UTF-8").to_owned())
        .collect()
}

fn found(root: &Path) -> Vec<String> {
    found_from(root, &root.join("home"))
}

fn after(arrange: impl Fn(&Path)) -> Vec<String> {
    let (_keep, root) = layout();
    arrange(&root);
    found(&root)
}

#[test]
fn the_search_ends_where_the_tool_ends() {
    let all = HOOKS.as_slice();
    let below = &HOOKS[1..];
    assert_eq!(
        after(|root| {
            dir(root, "o/.repo");
            whole_git(root, "o/m");
        }),
        all
    );
    assert_eq!(
        after(|root| {
            write(root, "o/.repo");
            whole_git(root, "o/m");
        }),
        all
    );
    assert_eq!(
        after(|root| {
            dir(root, "o/.repo");
            dir(root, "o/m/.repo");
        }),
        below
    );
    assert_eq!(after(|root| whole_git(root, "o/m")), below);
    assert_eq!(after(|root| write(root, "o/m/.git")), below);
    assert_eq!(after(|root| dir(root, "o/m/.jj")), below);
}

#[test]
fn a_git_folder_that_is_not_one_is_passed() {
    let below_a_whole_one = |arrange: fn(&Path)| {
        after(|root| {
            whole_git(root, "o");
            arrange(root);
        })
    };
    let empty: fn(&Path) = |root| dir(root, "o/m/.git");
    let no_head: fn(&Path) = |root| {
        dir(root, "o/m/.git/objects");
        dir(root, "o/m/.git/refs");
    };
    let file_jj: fn(&Path) = |root| write(root, "o/m/.jj");
    for arrange in [empty, no_head, file_jj] {
        assert_eq!(below_a_whole_one(arrange), HOOKS);
        assert_eq!(after(arrange), &HOOKS[2..]);
    }
}

/// `agy` 1.6.3 ends at some of these and git at none, so the level is searched and the search
/// goes on upwards.
#[test]
fn a_git_folder_with_a_head_that_is_not_surely_whole_only_widens_the_search() {
    let head: fn(&Path) = |root| text(root, "o/m/.git/HEAD", "ref: refs/heads/main\n");
    let no_refs: fn(&Path) = |root| {
        whole_git(root, "o/m");
        fs::remove_dir(root.join("o/m/.git/refs")).expect("refs");
    };
    let no_objects: fn(&Path) = |root| {
        whole_git(root, "o/m");
        fs::remove_dir(root.join("o/m/.git/objects")).expect("objects");
    };
    let refs_is_a_file: fn(&Path) = |root| {
        whole_git(root, "o/m");
        fs::remove_dir(root.join("o/m/.git/refs")).expect("refs");
        write(root, "o/m/.git/refs");
    };
    let common: fn(&Path) = |root| {
        whole_git(root, "o/m");
        text(root, "o/m/.git/commondir", "../elsewhere\n");
    };
    let empty_head: fn(&Path) = |root| {
        whole_git(root, "o/m");
        text(root, "o/m/.git/HEAD", "");
    };
    let odd_head: fn(&Path) = |root| {
        whole_git(root, "o/m");
        text(root, "o/m/.git/HEAD", "hello\n");
    };
    let folder_head: fn(&Path) = |root| {
        whole_git(root, "o/m");
        fs::remove_file(root.join("o/m/.git/HEAD")).expect("HEAD");
        dir(root, "o/m/.git/HEAD");
    };
    for (name, arrange) in [
        ("only HEAD", head),
        ("no refs", no_refs),
        ("no objects", no_objects),
        ("refs is a file", refs_is_a_file),
        ("commondir", common),
        ("empty HEAD", empty_head),
        ("odd HEAD", odd_head),
        ("HEAD is a folder", folder_head),
    ] {
        assert_eq!(after(arrange), &HOOKS[1..], "nothing above, {name}");
        let above = after(|root| {
            whole_git(root, "o");
            arrange(root);
        });
        assert_eq!(above, HOOKS, "a repository above, {name}");
    }
    let detached = after(|root| {
        whole_git(root, "o");
        whole_git(root, "o/m");
        text(root, "o/m/.git/HEAD", &format!("{}\n", "a1".repeat(20)));
    });
    assert_eq!(detached, &HOOKS[1..]);
}

#[test]
fn a_linked_worktree_ends_at_itself() {
    let (_keep, root) = layout();
    whole_git(&root, "o");
    dir(&root, "o/.git/worktrees/m");
    fs::write(
        root.join("o/m/.git"),
        format!("gitdir: {}/o/.git/worktrees/m\n", root.display()),
    )
    .expect("file");
    assert_eq!(found(&root), &HOOKS[1..]);
}

#[test]
fn without_a_repository_only_the_folder_counts() {
    assert_eq!(after(|_| {}), &HOOKS[2..]);
    assert_eq!(after(|root| dir(root, "o/.hg")), &HOOKS[2..]);
}

/// The dispatch's rule: a marker that cannot be followed ends nothing. The levels up to it are
/// searched all the same, as it may be where the tool ends.
#[test]
fn a_marker_that_cannot_be_followed_only_widens_the_search() {
    // Passed, and the search goes on to the sure one above.
    assert_eq!(
        after(|root| {
            whole_git(root, "o");
            symlink("/proc/self/cwd", root.join("o/m/.git")).expect("link");
        }),
        HOOKS
    );
    // Nothing sure above.
    for name in [".repo", ".jj", ".git"] {
        assert_eq!(
            after(|root| symlink("gone", root.join("o/m").join(name)).expect("link")),
            &HOOKS[1..],
            "{name}"
        );
    }
    // A sure one below.
    assert_eq!(
        after(|root| {
            whole_git(root, "o/m");
            symlink("gone", root.join("o/.repo")).expect("link");
            write(root, "o/m/.gemini/config.json");
        }),
        [
            "o/.agents/hooks.json",
            "o/m/.agents/hooks.json",
            "o/m/.gemini/config.json",
            "o/m/x/.agents/hooks.json",
        ]
    );
}

#[test]
fn every_name_is_found() {
    let (_keep, root) = root();
    whole_git(&root, "o/m");
    let mut expected = vec!["o/m/.gemini/config.json".to_owned()];
    for own in [".agents", ".agent", "_agents", "_agent"] {
        for name in [
            "hooks.json",
            "mcp_config.json",
            "plugins.json",
            "plugins.txt",
            "plugins/a",
            "agents.json",
            "agents.txt",
            "agents/a.md",
        ] {
            expected.push(format!("o/m/{own}/{name}"));
        }
    }
    for file in &expected {
        write(&root, file);
    }
    for file in [
        "o/m/x/.gemini/config.json",
        "o/m/.agents/settings.json",
        "o/m/.agents/skills/a",
        "o/m/.env",
    ] {
        write(&root, file);
    }
    expected.sort();
    assert_eq!(expected.len(), 33);
    let mut files = found(&root);
    files.sort();
    assert_eq!(files, expected);
}

#[test]
fn a_link_that_cannot_be_followed_counts_under_its_own_name() {
    let (_keep, root) = root();
    whole_git(&root, "o");
    dir(&root, "o/m/x/.agents/plugins");
    dir(&root, "o/m/x/.agent");
    symlink("/proc/self/cwd", root.join("o/m/.agents")).expect("link");
    symlink("/proc/self/cwd", root.join("o/.gemini")).expect("link");
    symlink("gone", root.join("o/m/x/.agents/hooks.json")).expect("link");
    symlink("gone", root.join("o/m/x/.agents/plugins/a")).expect("link");
    symlink("gone", root.join("o/m/x/.agent/agents")).expect("link");
    assert_eq!(
        found(&root),
        [
            "o/.gemini",
            "o/m/.agents",
            "o/m/x/.agent/agents",
            "o/m/x/.agents/hooks.json",
            "o/m/x/.agents/plugins/a",
        ]
    );
}

#[test]
fn the_users_own_level_is_left_out() {
    let (_keep, root) = root();
    whole_git(&root, "o");
    write(&root, "o/.gemini/config.json");
    write(&root, "o/.agents/hooks.json");
    write(&root, "o/m/.agents/hooks.json");
    symlink(root.join("o"), root.join("linked")).expect("link");
    for home in ["o", "linked"] {
        assert_eq!(
            found_from(&root, &root.join(home)),
            ["o/m/.agents/hooks.json"],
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
    dir(&root, "p/.agents/plugins");
    let closed = root.join("p/.agents/plugins");
    let mode = |mode| fs::set_permissions(&closed, fs::Permissions::from_mode(mode));
    mode(0o000).expect("closed");
    let folder = root.join("p");
    let result = trust_files(&Place {
        folder: &folder,
        home: &root.join("home"),
        var: &no_variable,
        command: "agy",
    });
    mode(0o700).expect("opened again");
    assert_eq!(
        result.map_err(|error| error.kind()),
        Err(ErrorKind::PermissionDenied)
    );
}

#[test]
fn they_cannot_be_left_out() {
    // `without` is false in every search above.
    assert_eq!(
        NOTE,
        "Antigravity는 이 폴더의 설정을 빼고 시작할 수 없습니다."
    );
    let (_keep, root) = root();
    let trust = || {
        let place = Place {
            folder: &root,
            home: &root.join("home"),
            var: &no_variable,
            command: "agy",
        };
        trust_files(&place).expect("readable")
    };
    // Without a file nothing is asked.
    assert_eq!((trust().without, trust().note), (false, None));
    write(&root, ".agents/hooks.json");
    assert_eq!((trust().without, trust().note), (false, Some(NOTE.into())));
}

#[test]
fn hooks_take_the_choice_away() {
    let offered = |shown: &[&str], command: &str| -> Vec<(String, String, String)> {
        let shown: Vec<PathBuf> = shown.iter().map(PathBuf::from).collect();
        permissions(FolderSettings::Use, &shown, command)
            .into_iter()
            .map(|choice| (choice.value, choice.label, choice.note))
            .collect()
    };
    let all: Vec<(String, String, String)> = [
        (
            "plan",
            "계획 먼저",
            "계획부터 세우게 합니다. 읽기 전용은 아닙니다. 파일을 바꾸거나 명령을 실행할 때는 묻습니다. Antigravity 설정에서 허용해 둔 것은 묻지 않습니다.",
        ),
        (
            "default",
            "실행 전에 묻기",
            "Antigravity 설정에서 허용해 둔 것은 묻지 않습니다.",
        ),
        (
            "accept-edits",
            "폴더 안 수정은 묻지 않기",
            "명령은 먼저 묻습니다. Antigravity 설정에서 허용해 둔 명령은 묻지 않습니다. 폴더 안의 훅 파일을 고치면 그 훅은 묻지 않고 실행됩니다.",
        ),
    ]
    .map(|(value, label, note)| (value.into(), label.into(), note.into()))
    .to_vec();
    let servers = ["/p/.agents/mcp_config.json", "/p/_agent/mcp_config.json"];
    assert_eq!(offered(&servers, "agy"), all);
    for file in [
        "/p/.agents/hooks.json",
        "/p/.agents/plugins.json",
        "/p/.agents/plugins.txt",
        "/p/.agents/plugins/a",
        "/p/.agents/plugins/mcp_config.json",
        "/p/.agents/agents.json",
        "/p/.agents/agents.txt",
        "/p/.agents/agents/a.md",
        "/p/.gemini/config.json",
        "/p/.agents",
    ] {
        assert!(offered(&[servers[0], file], "agy").is_empty(), "{file}");
    }
    assert!(offered(&[], &format!("agy {SKIP}")).is_empty());
    let hooks = [PathBuf::from("/p/.agents/hooks.json")];
    for trust in [FolderSettings::NotAsked, FolderSettings::Without] {
        assert_eq!(permissions(trust, &hooks, "agy").len(), 3);
    }
}

#[test]
fn a_command_that_skips_every_question_is_remembered() {
    let recalled = |command: &str| {
        let mut open = Open::default();
        open.settings.permission = Some("plan".into());
        recall(
            &mut open,
            &Place {
                folder: Path::new("/p"),
                home: Path::new("/h"),
                var: &no_variable,
                command,
            },
        );
        open.settings.permission
    };
    assert_eq!(recalled(&format!("agy {SKIP}")).as_deref(), Some(SKIP));
    for command in [
        "agy",
        "agy --dangerously-skip-permissions=false",
        "NOTE=--dangerously-skip-permissions agy",
        "agy --agent=--dangerously-skip-permissions",
    ] {
        assert_eq!(recalled(command).as_deref(), Some("plan"), "{command}");
    }
    let split = "agy --dangerously-'skip'-permissions";
    assert_eq!(recalled(split).as_deref(), Some(SKIP));
    assert!(permissions(FolderSettings::NotAsked, &[], split).is_empty());
}
