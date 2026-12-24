use super::trust::{files, files_within};
use crate::adapter::{Place, TrustFiles};
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// One of each kind of file Claude Code reads in a folder, in path order.
const EIGHT: [&str; 8] = [
    ".claude/agents/a.md",
    ".claude/commands/c.md",
    ".claude/scheduled_tasks.json",
    ".claude/settings.json",
    ".claude/settings.local.json",
    ".claude/skills/p/.claude-plugin/plugin.json",
    ".claude/skills/s/SKILL.md",
    ".mcp.json",
];
const MCP: &str = ".mcp.json";
const LOCAL: &str = ".claude/settings.local.json";
const SKILL: &str = ".claude/skills/s/SKILL.md";
const COMMAND: &str = ".claude/commands/c.md";
const AGENT: &str = ".claude/agents/a.md";
/// What a folder between the opened one and the top gives.
const BETWEEN: [&str; 4] = [MCP, SKILL, COMMAND, AGENT];

fn write(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, text).expect("file");
}

fn eight(root: &Path, folder: &str) {
    for file in EIGHT {
        write(root, &format!("{folder}/{file}"), "");
    }
}

fn link(root: &Path, at: &str, to: &str) {
    let at = root.join(at);
    fs::create_dir_all(at.parent().expect("parent")).expect("folders");
    symlink(root.join(to), at).expect("link");
}

/// A temporary folder with no `.git` above it: one left in `/tmp` would be the top of every tree.
fn root() -> (TempDir, PathBuf) {
    let base = [std::env::temp_dir(), PathBuf::from("/dev/shm")]
        .into_iter()
        .find(|base| base.ancestors().all(|above| !above.join(".git").exists()))
        .expect("a folder outside every repository");
    let folder = tempfile::tempdir_in(base).expect("folder");
    let root = fs::canonicalize(folder.path()).expect("real path");
    (folder, root)
}

fn look(root: &Path, folder: &str, config: Option<&Path>, command: &str) -> TrustFiles {
    let var = |name: &str| -> Option<OsString> {
        (name == "CLAUDE_CONFIG_DIR")
            .then(|| config.map(|config| config.as_os_str().to_owned()))
            .flatten()
    };
    let place = Place {
        folder: &root.join(folder),
        home: &root.join("home"),
        var: &var,
        command,
    };
    files(&place).expect("readable")
}

fn relative(root: &Path, trust: &TrustFiles) -> Vec<String> {
    let mut sorted = trust.files.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(trust.files, sorted, "in path order, once each");
    trust
        .files
        .iter()
        .map(|file| {
            let file = file.strip_prefix(root).expect("below the root");
            file.to_str().expect("UTF-8").to_owned()
        })
        .collect()
}

/// The found files of `folder`, relative to `root`.
fn found(root: &Path, folder: &str) -> Vec<String> {
    let trust = look(root, folder, None, "claude");
    assert!(trust.without);
    relative(root, &trust)
}

/// `names` below each folder, in path order.
fn below(groups: &[(&str, &[&str])]) -> Vec<String> {
    let mut all: Vec<PathBuf> = groups
        .iter()
        .flat_map(|(folder, names)| names.iter().map(|name| Path::new(folder).join(name)))
        .collect();
    all.sort();
    all.iter()
        .map(|file| file.to_str().expect("UTF-8").to_owned())
        .collect()
}

fn tree(root: &Path) {
    for folder in [".", "repo", "repo/a", "repo/a/b", "repo/a/b/c"] {
        eight(root, folder);
    }
}

#[test]
fn a_folder_of_a_repository_finds_what_claude_reads_there() {
    let (_keep, root) = root();
    tree(&root);
    write(&root, "repo/.git/HEAD", "ref: refs/heads/main\n");
    let top = [MCP, LOCAL, SKILL, COMMAND, AGENT];
    let expected = below(&[
        ("", &[MCP]),
        ("repo", &top),
        ("repo/a", &BETWEEN),
        ("repo/a/b", &EIGHT),
    ]);
    assert_eq!(expected.len(), 18);
    assert_eq!(found(&root, "repo/a/b"), expected);
}

#[test]
fn anything_named_git_is_the_top() {
    let gone = "gitdir: /nowhere/at/all\n";
    for marker in [None, Some("x"), Some(gone)] {
        let (_keep, root) = root();
        match marker {
            None => fs::create_dir_all(root.join("repo/.git")).expect("empty .git"),
            Some(text) => write(&root, "repo/.git", text),
        }
        write(&root, &format!("repo/{LOCAL}"), "{}");
        fs::create_dir_all(root.join("repo/sub")).expect("folder");
        // Where a `gitdir:` leads nowhere, the user is asked about the file that says it.
        let names: &[&str] = if marker == Some(gone) {
            &[LOCAL, ".git"]
        } else {
            &[LOCAL]
        };
        assert_eq!(
            found(&root, "repo/sub"),
            below(&[("repo", names)]),
            "{marker:?}"
        );
    }

    let (_keep, root) = root();
    write(&root, "repo/.git/HEAD", "ref: refs/heads/main\n");
    write(&root, &format!("repo/{SKILL}"), "");
    write(&root, &format!("repo/in/{LOCAL}"), "{}");
    fs::create_dir_all(root.join("repo/in/.git")).expect("empty .git");
    fs::create_dir_all(root.join("repo/in/sub")).expect("folder");
    assert_eq!(found(&root, "repo/in/sub"), below(&[("repo/in", &[LOCAL])]));

    // A link to nothing is not there.
    fs::remove_dir(root.join("repo/in/.git")).expect("removed");
    link(&root, "repo/in/.git", "nowhere");
    assert_eq!(found(&root, "repo/in/sub"), below(&[("repo", &[SKILL])]));
}

#[test]
fn without_git_the_folders_above_count_too() {
    let (_keep, root) = root();
    tree(&root);
    let expected = below(&[
        ("", &BETWEEN),
        ("repo", &BETWEEN),
        ("repo/a", &BETWEEN),
        ("repo/a/b", &EIGHT),
    ]);
    assert_eq!(expected.len(), 20);
    assert_eq!(found(&root, "repo/a/b"), expected);

    let (_keep, empty) = self::root();
    fs::create_dir_all(empty.join("made")).expect("folder");
    assert_eq!(found(&empty, "made"), Vec::<String>::new());
}

/// A linked worktree `<at>` of the git folder `<common>`.
fn worktree(root: &Path, at: &str, common: &str) {
    write(root, &format!("{common}/worktrees/w/commondir"), "../..\n");
    let gitdir = root.join(common).join("worktrees/w");
    write(
        root,
        &format!("{at}/.git"),
        &format!("gitdir: {}\n", gitdir.display()),
    );
}

#[test]
fn a_linked_worktree_finds_the_local_files_of_the_main_checkout() {
    let (_keep, root) = root();
    write(&root, "repo/.git/HEAD", "ref: refs/heads/main\n");
    eight(&root, "repo");
    eight(&root, "repo/a");
    worktree(&root, "wt", "repo/.git");
    fs::create_dir_all(root.join("wt/a")).expect("folder");
    let local = [LOCAL, SKILL, COMMAND, AGENT];
    assert_eq!(
        found(&root, "wt/a"),
        below(&[("repo", &local), ("repo/a", &local)])
    );
}

#[test]
fn a_git_folder_of_another_name_is_looked_at() {
    let (_keep, root) = root();
    write(&root, "down/.git", "gitdir: g/worktrees/w\n");
    write(&root, "down/g/worktrees/w/commondir", "../..\n");
    eight(&root, "down/g");
    assert_eq!(
        found(&root, "down"),
        below(&[("down/g", &[SKILL, COMMAND, AGENT])])
    );
    fs::remove_file(root.join("down/g/worktrees/w/commondir")).expect("removed");
    assert_eq!(found(&root, "down"), Vec::<String>::new());
}

#[test]
fn the_users_own_folder_is_not_asked_about() {
    let kept = [
        ".claude/scheduled_tasks.json",
        ".claude/settings.json",
        ".claude/settings.local.json",
    ];
    let (_keep, root) = root();
    eight(&root, "home");
    assert_eq!(found(&root, "home"), below(&[("home", &kept)]));
    fs::create_dir_all(root.join("home/proj")).expect("folder");
    assert_eq!(found(&root, "home/proj"), Vec::<String>::new());

    // Named through a link inside the opened folder.
    eight(&root, "w");
    link(&root, "w/config", "w/.claude");
    let trust = look(&root, "w", Some(&root.join("w/config")), "claude");
    assert_eq!(
        relative(&root, &trust),
        below(&[("w", &kept), ("w", &[MCP])])
    );

    fs::create_dir_all(root.join("linked")).expect("folder");
    link(&root, "linked/.claude", "home/.claude");
    assert_eq!(found(&root, "linked"), below(&[("linked", &kept)]));

    let inside = "home/.claude/plugins/x";
    let theirs = [MCP, ".claude/skills/a/SKILL.md"];
    for file in theirs {
        write(&root, &format!("{inside}/{file}"), "");
    }
    assert_eq!(found(&root, inside), below(&[(inside, &theirs)]));
}

#[test]
fn names_links_and_depth_are_read_like_claude_does() {
    let (_keep, root) = root();
    let deep = "commands/1/2/3/4/5/6/7/8/9/10/11/deep.md";
    let read = [
        "agents/.hidden.md",
        "agents/sub/b.md",
        "commands/.dot/b.md",
        "commands/.hidden.md",
        deep,
        "commands/x/SKILL.md",
        "skills/.dot/SKILL.md",
    ];
    for file in read {
        write(&root, &format!("w/.claude/{file}"), "");
    }
    for file in [
        "skills/lower/skill.md",
        "skills/upper/SKILL.MD",
        "skills/x.md",
        "skills/a/b/SKILL.md",
        "commands/x.MD",
        "commands/x.txt",
        "agents/x.MD",
    ] {
        write(&root, &format!("w/.claude/{file}"), "");
    }
    write(&root, "away/skill/SKILL.md", "");
    write(&root, "away/file.md", "");
    write(&root, "away/commands/c.md", "");
    link(&root, "w/.claude/skills/linked", "away/skill");
    link(&root, "w/.claude/skills/file/SKILL.md", "away/file.md");
    link(&root, "w/.claude/commands/file.md", "away/file.md");
    link(&root, "w/.claude/commands/linked", "away/commands");
    let linked = [
        "commands/file.md",
        "commands/linked/c.md",
        "skills/file/SKILL.md",
        "skills/linked/SKILL.md",
    ];
    let expected: Vec<String> = read
        .iter()
        .chain(&linked)
        .map(|file| format!(".claude/{file}"))
        .collect();
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_eq!(found(&root, "w"), below(&[("w", &expected)]));

    // All of `.claude` may be a link.
    write(&root, "away/whole/commands/c.md", "");
    fs::create_dir_all(root.join("v")).expect("folder");
    link(&root, "v/.claude", "away/whole");
    assert_eq!(found(&root, "v"), below(&[("v", &[COMMAND])]));
}

#[test]
fn a_link_that_turns_in_a_circle_ends() {
    let (_keep, root) = root();
    write(&root, "w/.claude/commands/c.md", "");
    write(&root, "w/.claude/commands/sub/d.md", "");
    link(&root, "w/.claude/commands/again", "w/.claude/commands");
    link(&root, "w/.claude/commands/sub/up", "w/.claude/commands");
    let expected = [COMMAND, ".claude/commands/sub/d.md"];
    assert_eq!(found(&root, "w"), below(&[("w", &expected)]));

    // c.md, sub, again, sub/d.md and sub/up.
    let var = |_: &str| None;
    let place = Place {
        folder: &root.join("w"),
        home: &root.join("home"),
        var: &var,
        command: "claude",
    };
    assert!(files_within(&place, 5).is_ok());
    assert!(files_within(&place, 4).is_err());
}

#[test]
fn a_folder_that_cannot_be_read_is_an_error() {
    let (_keep, root) = root();
    write(&root, "w/.claude/commands/c.md", "");
    let closed = root.join("w/.claude/commands");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).expect("closed");
    // Root reads it anyway.
    if fs::read_dir(&closed).is_err() {
        let var = |_: &str| None;
        let place = Place {
            folder: &root.join("w"),
            home: &root.join("home"),
            var: &var,
            command: "claude",
        };
        assert!(files(&place).is_err());
    }
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).expect("opened");
}

#[test]
fn a_file_the_command_names_cannot_be_left_out() {
    let (_keep, root) = root();
    fs::create_dir_all(root.join("w")).expect("folder");
    let own = format!("claude --settings={}", root.join("w/own.json").display());
    let commands = [
        ("claude", true, vec![]),
        ("claude --mcp-config=/x/a.json", true, vec![]),
        ("claude --settings '{\"a\": 1}'", true, vec![]),
        ("claude --plugin-dir ~/p", true, vec![]),
        ("claude --setting-sources project", true, vec![]),
        (
            "claude --mcp-config tools.json",
            false,
            vec!["w/tools.json"],
        ),
        (
            "claude --mcp-config /a.json b.json --model opus",
            false,
            vec!["w/b.json"],
        ),
        ("claude --settings=own.json", false, vec!["w/own.json"]),
        (own.as_str(), false, vec!["w/own.json"]),
        ("claude --plugin-dir \"plug\"", false, vec!["w/plug"]),
        // One word to a shell, though it has a space.
        (
            "claude --settings \"my settings.json\"",
            false,
            vec!["w/my settings.json"],
        ),
        ("claude --plugin-dir=my\\ plug", false, vec!["w/my plug"]),
        (
            "sh -c 'claude --settings own.json'",
            false,
            vec!["w/own.json"],
        ),
    ];
    // What is not there yet cannot be left out either.
    for (command, without, _) in &commands {
        let trust = look(&root, "w", None, command);
        assert_eq!(trust.without, *without, "{command}");
        assert_eq!(trust.files, Vec::<PathBuf>::new(), "{command}");
    }
    for file in [
        "w/tools.json",
        "w/b.json",
        "w/own.json",
        "w/plug/x",
        "w/opus",
        "w/my settings.json",
        "w/my plug/x",
    ] {
        write(&root, file, "");
    }
    write(&root, "home/p/x", "");
    for (command, without, listed) in &commands {
        let trust = look(&root, "w", None, command);
        assert_eq!(trust.without, *without, "{command}");
        assert_eq!(relative(&root, &trust), *listed, "{command}");
    }
}

/// The daemon's `/proc/self` is not the tool's: here the way leads into this crate or nowhere.
#[test]
fn a_link_through_proc_is_asked_about_and_not_looked_into() {
    let (_keep, root) = root();
    let at = |name: &str, to: &str| link(&root, name, to);
    at("folder/.claude", "/proc/self/cwd/evil");
    assert_eq!(found(&root, "folder"), below(&[("folder", &[".claude"])]));
    // Something is there for the daemon, but it is not what the tool will see.
    at("there/.claude", "/proc/self/cwd/src");
    at("there/.mcp.json", "/proc/self/cwd/Cargo.toml");
    assert_eq!(
        found(&root, "there"),
        below(&[("there", &[".claude", MCP])])
    );
    at("w/.mcp.json", "/proc/self/cwd/evil.json");
    at("w/.claude/skills/s", "/proc/self/cwd/evil");
    at("w/.claude/commands/x.md", "/proc/self/cwd/evil.md");
    at("w/.claude/agents", "/dev/fd/evil");
    let expected = [
        MCP,
        ".claude/agents",
        ".claude/commands/x.md",
        ".claude/skills/s",
    ];
    assert_eq!(found(&root, "w"), below(&[("w", &expected)]));
}

#[test]
fn a_link_that_leads_nowhere_is_asked_about() {
    let (_keep, root) = root();
    link(&root, "w/.claude/settings.json", "gone");
    assert_eq!(
        found(&root, "w"),
        below(&[("w", &[".claude/settings.json"])])
    );
}

#[test]
fn a_git_link_through_proc_is_an_error() {
    let (_keep, root) = root();
    link(&root, "w/.git", "/proc/self/cwd");
    let var = |_: &str| None;
    let place = Place {
        folder: &root.join("w"),
        home: &root.join("home"),
        var: &var,
        command: "claude",
    };
    assert!(files(&place).is_err());
}

#[test]
fn a_git_file_that_leads_through_proc_is_asked_about() {
    let (_keep, root) = root();
    for gitdir in ["/proc/self/cwd/g", "/proc/1/cwd"] {
        write(&root, "w/.git", &format!("gitdir: {gitdir}\n"));
        assert_eq!(found(&root, "w"), ["w/.git"], "{gitdir}");
    }
    write(&root, "w/.git", "gitdir: g\n");
    write(&root, "w/g/commondir", "/proc/self/cwd\n");
    assert_eq!(found(&root, "w"), ["w/.git"]);
}

#[test]
fn a_git_folder_found_only_by_cleaning_the_path_is_looked_at() {
    let (_keep, root) = root();
    write(&root, "w/.git", "gitdir: missing/../g/worktrees/w\n");
    write(&root, "w/g/worktrees/w/commondir", "../..\n");
    eight(&root, "w/g");
    let mut expected = below(&[("w/g", &[SKILL, COMMAND, AGENT])]);
    expected.insert(0, "w/.git".into());
    assert_eq!(found(&root, "w"), expected);
}

#[test]
fn a_checkout_beside_the_common_folder_through_proc_is_asked_about() {
    let (_keep, root) = root();
    write(&root, "store/repo.git/worktrees/w/commondir", "../..\n");
    write(&root, &format!("store/repo.git/{SKILL}"), "");
    link(&root, "store/.git", "/proc/self/cwd");
    let gitdir = root.join("store/repo.git/worktrees/w");
    write(&root, "wt/.git", &format!("gitdir: {}\n", gitdir.display()));
    assert_eq!(
        found(&root, "wt"),
        below(&[("store/repo.git", &[SKILL]), ("wt", &[".git"])])
    );

    // A target that only a program which cleans the path first can follow.
    fs::remove_file(root.join("store/.git")).expect("removed");
    write(&root, "store/.git", "gitdir: missing/../repo.git\n");
    write(&root, &format!("store/{LOCAL}"), "{}");
    let expected: [(&str, &[&str]); 3] = [
        ("store", &[LOCAL]),
        ("store/repo.git", &[SKILL]),
        ("wt", &[".git"]),
    ];
    assert_eq!(found(&root, "wt"), below(&expected));
}

#[test]
fn a_worktree_without_its_main_checkout_is_asked_about() {
    let (_keep, root) = root();
    write(&root, "wt/.git", "gitdir: ../gone/.git/worktrees/w\n");
    assert_eq!(found(&root, "wt"), ["wt/.git"]);
}

#[test]
fn a_submodule_adds_nothing() {
    let (_keep, root) = root();
    write(&root, "repo/.git/HEAD", "ref: refs/heads/main\n");
    write(
        &root,
        "repo/.git/modules/sub/HEAD",
        "ref: refs/heads/main\n",
    );
    write(&root, "repo/sub/.git", "gitdir: ../.git/modules/sub\n");
    write(&root, &format!("repo/sub/{LOCAL}"), "{}");
    assert_eq!(found(&root, "repo/sub"), below(&[("repo/sub", &[LOCAL])]));
}

#[test]
fn a_named_link_that_leaves_the_folder_counts() {
    let (_keep, root) = root();
    write(&root, "away/x.json", "");
    link(&root, "w/own.json", "away/x.json");
    link(&root, "w/dir", "away");
    for name in ["own.json", "dir/x.json"] {
        let command = format!("claude --settings={}", root.join("w").join(name).display());
        let trust = look(&root, "w", None, &command);
        assert!(!trust.without, "{name}");
        assert_eq!(relative(&root, &trust), [format!("w/{name}")], "{name}");
    }
}

#[test]
fn a_named_value_with_a_variable_is_asked_about() {
    let (_keep, root) = root();
    fs::create_dir_all(root.join("w")).expect("folder");
    for command in [
        "claude --settings $PWD/tools.json",
        "claude --mcp-config \"${PWD}/tools.json\"",
    ] {
        let trust = look(&root, "w", None, command);
        assert!(!trust.without, "{command}");
        assert_eq!(trust.files, Vec::<PathBuf>::new(), "{command}");
        write(&root, "w/tools.json", "");
        let trust = look(&root, "w", None, command);
        assert_eq!(relative(&root, &trust), ["w/tools.json"], "{command}");
        fs::remove_file(root.join("w/tools.json")).expect("removed");
    }
    // Nobody knows what these name.
    for (command, listed) in [
        ("claude --settings \"$MINE\"", "w/$MINE"),
        ("claude --settings=$HOME/$MINE", "w/$HOME/$MINE"),
        ("claude --plugin-dir /a/$MINE", "w/a/$MINE"),
        ("claude --settings `which`", "w/`which`"),
    ] {
        let trust = look(&root, "w", None, command);
        assert!(!trust.without, "{command}");
        assert_eq!(relative(&root, &trust), [listed], "{command}");
    }
}

#[test]
fn a_linked_common_git_folder_is_looked_at_under_both_names() {
    let (_keep, root) = root();
    eight(&root, "x");
    eight(&root, "store/g");
    write(&root, "store/g/worktrees/w/commondir", "../..\n");
    link(&root, "x/.git", "store/g");
    let gitdir = root.join("x/.git/worktrees/w");
    write(&root, "wt/.git", &format!("gitdir: {}\n", gitdir.display()));
    assert_eq!(
        found(&root, "wt"),
        below(&[
            ("x", &[LOCAL, SKILL, COMMAND, AGENT]),
            ("store/g", &[SKILL, COMMAND, AGENT]),
        ])
    );
}
