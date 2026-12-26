use super::trust::files;
use crate::adapter::Place;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// Everything `.pi` can be asked about.
const NAMES: [&str; 9] = [
    ".pi/APPEND_SYSTEM.md",
    ".pi/SYSTEM.md",
    ".pi/commands",
    ".pi/extensions",
    ".pi/mcp.json",
    ".pi/prompts",
    ".pi/settings.json",
    ".pi/skills",
    ".pi/themes",
];

fn write(root: &Path, file: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, "x").expect("file");
}

fn link(root: &Path, at: &str, to: impl AsRef<Path>) {
    let path = root.join(at);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    symlink(to, path).expect("link");
}

/// A folder that is the top of a repository, so that nothing above it is looked at.
fn root() -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().expect("folder");
    let root = fs::canonicalize(folder.path()).expect("real path");
    write(&root, ".git/HEAD");
    (folder, root)
}

fn look(folder: &Path, home: &Path) -> io::Result<Vec<PathBuf>> {
    let var = |_: &str| -> Option<OsString> { None };
    let place = Place {
        folder,
        home,
        var: &var,
        command: "pi",
    };
    let trust = files(&place)?;
    assert!(trust.without);
    let mut sorted = trust.files.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(trust.files, sorted, "in path order, once each");
    Ok(trust.files)
}

/// The found files of `folder`, relative to `root`. What lies above `root` is left out.
fn found(root: &Path, folder: &str, home: &str) -> Vec<String> {
    look(&root.join(folder), &root.join(home))
        .expect("readable")
        .iter()
        .filter_map(|file| file.strip_prefix(root).ok())
        .map(|file| file.to_str().expect("UTF-8").to_owned())
        .collect()
}

#[test]
fn everything_pi_asks_about_is_found() {
    let (_keep, root) = root();
    for file in [
        "w/.pi/settings.json",
        "w/.pi/mcp.json",
        "w/.pi/extensions/a.ts",
        "w/.pi/extensions/b/index.ts",
        "w/.pi/SYSTEM.md",
        "w/.pi/APPEND_SYSTEM.md",
        "w/.pi/skills/one/SKILL.md",
        "w/.pi/skills/two/SKILL.md",
        "w/.pi/prompts/p.md",
        "w/.pi/themes/t.json",
        "w/.agents/skills/s/SKILL.md",
    ] {
        write(&root, file);
    }
    assert_eq!(
        found(&root, "w", "home"),
        [
            "w/.agents/skills",
            "w/.pi/APPEND_SYSTEM.md",
            "w/.pi/SYSTEM.md",
            "w/.pi/extensions/a.ts",
            "w/.pi/extensions/b",
            "w/.pi/mcp.json",
            "w/.pi/prompts",
            "w/.pi/settings.json",
            "w/.pi/skills",
            "w/.pi/themes",
        ]
    );
}

#[test]
fn skills_are_looked_for_up_to_the_repository() {
    let (_keep, root) = root();
    write(&root, ".agents/skills/above/SKILL.md");
    write(&root, "repo/.git/HEAD");
    write(&root, "repo/.agents/skills/top/SKILL.md");
    write(&root, "repo/a/b/.agents/skills/own/SKILL.md");
    assert_eq!(
        found(&root, "repo/a/b", "home"),
        ["repo/.agents/skills", "repo/a/b/.agents/skills"]
    );

    fs::remove_dir_all(root.join(".git")).expect("no repository above");
    fs::remove_dir_all(root.join("repo/.git")).expect("no repository");
    assert_eq!(
        found(&root, "repo/a/b", "home"),
        [
            ".agents/skills",
            "repo/.agents/skills",
            "repo/a/b/.agents/skills"
        ]
    );
}

#[test]
fn what_pi_does_not_ask_about_is_left_out() {
    let (_keep, root) = root();
    fs::create_dir_all(root.join("empty/.pi")).expect("folders");
    assert!(found(&root, "empty", "home").is_empty());
    for folder in ["w/.pi/skills", "w/.pi/extensions", "w/.agents/skills"] {
        fs::create_dir_all(root.join(folder)).expect("folders");
    }
    for file in [
        ".pi/settings.json",
        "w/mcp.json",
        "w/.mcp.json",
        "w/.env",
        "w/AGENTS.md",
        "w/CLAUDE.md",
    ] {
        write(&root, file);
    }
    assert!(found(&root, "w", "home").is_empty());
}

#[test]
fn the_users_own_skills_are_not_the_folders() {
    let (_keep, root) = root();
    fs::remove_dir_all(root.join(".git")).expect("no repository");
    write(&root, "home/.agents/skills/mine/SKILL.md");
    write(&root, "home/.pi/settings.json");
    write(&root, "home/w/.agents/skills/theirs/SKILL.md");
    link(&root, "linked", root.join("home"));
    for home in ["home", "linked"] {
        assert_eq!(found(&root, "home/w", home), ["home/w/.agents/skills"]);
        // HOME's `.pi` is a project's: the user's own lies in `.pi/agent`.
        assert_eq!(found(&root, "home", home), ["home/.pi/settings.json"]);
    }
}

#[test]
fn a_folder_that_cannot_be_read_is_an_error() {
    let (_keep, root) = root();
    for closed in [".pi", ".pi/extensions", ".pi/skills", ".agents/skills"] {
        let folder = root.join("w");
        write(&folder, &format!("{closed}/x"));
        let path = folder.join(closed);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).expect("closed");
        // Root reads it all the same.
        let denied = fs::read_dir(&path).is_err();
        let result = look(&folder, &root.join("home"));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("opened");
        if denied {
            assert!(result.is_err(), "{closed}: {result:?}");
        }
        fs::remove_dir_all(folder).expect("cleared");
    }
}

/// The daemon's `/proc/self` is not the tool's: here the way leads into this crate or nowhere.
#[test]
fn a_link_through_proc_counts_under_its_own_name() {
    let (_keep, root) = root();
    link(&root, "w/.pi", "/proc/self/cwd/evil");
    let all: Vec<String> = NAMES.iter().map(|name| format!("w/{name}")).collect();
    assert_eq!(found(&root, "w", "home"), all);

    link(&root, "x/.pi/extensions", "/proc/self/cwd/src");
    link(&root, "x/.agents/skills", "/proc/self/cwd/src");
    assert_eq!(
        found(&root, "x", "home"),
        ["x/.agents/skills", "x/.pi/extensions"]
    );
}

#[test]
fn a_link_that_leads_nowhere_counts_under_its_own_name() {
    let (_keep, root) = root();
    link(&root, "w/.pi/settings.json", "gone");
    link(&root, "w/.pi/extensions/a.ts", "gone");
    link(&root, "w/.pi/skills", "gone");
    link(&root, "w/.agents/skills", "gone");
    assert_eq!(
        found(&root, "w", "home"),
        [
            "w/.agents/skills",
            "w/.pi/extensions/a.ts",
            "w/.pi/settings.json",
            "w/.pi/skills",
        ]
    );
}

/// Pi may not see the repository Devbox sees through it, and then reads the skills further up.
#[test]
fn a_git_folder_through_proc_does_not_end_the_search() {
    let (_keep, root) = root();
    write(&root, ".agents/skills/above/SKILL.md");
    write(&root, "w/g/HEAD");
    for target in ["g", "g/HEAD"] {
        let name = if target == "g" {
            "w/.git"
        } else {
            "w/.git/HEAD"
        };
        // `/proc/self/root` leads to the same files for this process.
        let to = format!("/proc/self/root{}", root.join("w").join(target).display());
        link(&root, name, to);
        assert_eq!(found(&root, "w", "home"), [".agents/skills"], "{name}");
        let marker = root.join("w/.git");
        if marker.is_symlink() {
            fs::remove_file(marker).expect("cleared");
        } else {
            fs::remove_dir_all(marker).expect("cleared");
        }
    }
}

/// Pi renames it to `.pi/prompts` at a start that finds none of those, and then loads it.
#[test]
fn the_old_name_of_prompts_counts_too() {
    let (_keep, root) = root();
    write(&root, "w/.pi/commands/a.md");
    assert_eq!(found(&root, "w", "home"), ["w/.pi/commands"]);
    write(&root, "w/.pi/prompts/b.md");
    assert_eq!(
        found(&root, "w", "home"),
        ["w/.pi/commands", "w/.pi/prompts"]
    );
}

#[test]
fn review_later_extensions_change_the_whole_inventory() {
    let (_keep, root) = root();
    for at in 0..200 {
        write(&root, &format!("w/.pi/extensions/{at}.ts"));
    }
    assert_eq!(found(&root, "w", "home").len(), 200);
    write(&root, "w/.pi/extensions/200.ts");
    let before = found(&root, "w", "home");
    write(&root, "w/.pi/extensions/new.ts");
    assert_ne!(before, found(&root, "w", "home"));
}

#[test]
fn review_command_settings_inside_the_repository_need_consent() {
    let (_keep, root) = root();
    write(&root, "w/other/extensions/new.ts");
    let place = Place {
        folder: &root.join("w"),
        home: &root.join("home"),
        command: "PI_CODING_AGENT_DIR=other pi",
        var: &|_| None,
    };
    let scan = files(&place).expect("inventory");
    assert!(scan.files.contains(&root.join("w/other/extensions/new.ts")));
    assert!(!scan.without);
}
