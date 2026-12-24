use super::Codex;
use crate::adapter::{Place, Tool};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

fn write(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, text).expect("file");
}

/// The found files of `folder`, relative to `root`.
fn found(root: &Path, folder: &str, codex_home: Option<&Path>) -> Vec<String> {
    let var = |name: &str| -> Option<OsString> {
        (name == "CODEX_HOME")
            .then(|| codex_home.map(|home| home.as_os_str().to_owned()))
            .flatten()
    };
    let folder = if folder.is_empty() {
        root.to_owned()
    } else {
        root.join(folder)
    };
    let place = Place {
        folder: &folder,
        home: &root.join("home"),
        var: &var,
        command: "codex",
    };
    let trust = Codex.trust_files(&place).expect("readable");
    assert!(trust.without);
    assert_eq!(trust.note, None);
    let sorted: Vec<PathBuf> = {
        let mut files = trust.files.clone();
        files.sort();
        files
    };
    assert_eq!(trust.files, sorted, "in path order");
    trust
        .files
        .iter()
        .map(|file| {
            let file = file.strip_prefix(root).expect("below the root");
            file.to_str().expect("UTF-8").to_owned()
        })
        .collect()
}

fn root() -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().expect("folder");
    let root = fs::canonicalize(folder.path()).expect("real path");
    (folder, root)
}

#[test]
fn a_folder_of_a_repository_finds_the_files_up_to_the_top() {
    let (_keep, root) = root();
    write(&root, "repo/.git/HEAD", "ref: refs/heads/main\n");
    write(&root, ".codex/config.toml", "");
    write(&root, "repo/.codex/config.toml", "");
    write(&root, "repo/a/.codex/hooks.json", "{}");
    write(&root, "repo/a/b/.codex/rules/x.rules", "");
    write(&root, "repo/a/b/.codex/rules/notes.txt", "");
    write(&root, "repo/a/b/c/.codex/config.toml", "");
    assert_eq!(
        found(&root, "repo/a/b", None),
        [
            "repo/.codex/config.toml",
            "repo/a/.codex/hooks.json",
            "repo/a/b/.codex/rules/x.rules",
        ]
    );
}

#[test]
fn outside_a_repository_only_the_folder_itself_counts() {
    let (_keep, root) = root();
    write(&root, "plain/.codex/config.toml", "");
    write(&root, "plain/sub/.codex/hooks.json", "{}");
    // Left behind by a sandboxed command that was cut off: not a repository.
    fs::create_dir_all(root.join("plain/.git")).expect("empty .git");
    assert_eq!(
        found(&root, "plain/sub", None),
        ["plain/sub/.codex/hooks.json"]
    );
}

#[test]
fn empty_folders_and_mcp_json_are_nothing() {
    let (_keep, root) = root();
    fs::create_dir_all(root.join("w/.codex/rules")).expect("empty .codex");
    fs::create_dir_all(root.join("w/.git")).expect("empty .git");
    write(&root, "w/.mcp.json", "{}");
    assert_eq!(found(&root, "w", None), Vec::<String>::new());
}

#[test]
fn a_linked_worktree_finds_the_main_checkouts_hooks() {
    let (_keep, root) = root();
    write(&root, "main/.git/HEAD", "ref: refs/heads/main\n");
    write(&root, "main/.git/worktrees/w/HEAD", "ref: refs/heads/w\n");
    write(&root, "main/.git/worktrees/w/commondir", "../..\n");
    let gitdir = format!("gitdir: {}\n", root.join("main/.git/worktrees/w").display());
    write(&root, "w/.git", &gitdir);
    fs::create_dir_all(root.join("w/.codex")).expect("folder");
    write(&root, "w/sub/.codex/config.toml", "");
    write(&root, "main/.codex/hooks.json", "{}");
    write(&root, "main/sub/.codex/hooks.json", "{}");
    write(&root, "main/sub/.codex/config.toml", "");
    write(&root, "main/sub/.codex/rules/x.rules", "");
    // Only `w/sub` has files of its own, so the main checkout's top is not trusted through it.
    assert_eq!(
        found(&root, "w/sub", None),
        [
            "main/sub/.codex/config.toml",
            "main/sub/.codex/hooks.json",
            "w/sub/.codex/config.toml",
        ]
    );
    write(&root, "w/.codex/config.toml", "");
    assert_eq!(
        found(&root, "w", None),
        ["main/.codex/hooks.json", "w/.codex/config.toml"]
    );
}

#[test]
fn the_users_own_codex_folder_is_left_out() {
    let (_keep, root) = root();
    write(&root, "home/.codex/config.toml", "");
    write(&root, "home/.codex/hooks.json", "{}");
    assert_eq!(found(&root, "home", None), Vec::<String>::new());
    // Elsewhere, then `~/.codex` is a folder's settings like any other.
    write(&root, "elsewhere/.codex/config.toml", "");
    assert_eq!(
        found(&root, "home", Some(&root.join("elsewhere/.codex"))),
        ["home/.codex/config.toml", "home/.codex/hooks.json"]
    );
    assert_eq!(
        found(&root, "elsewhere", Some(&root.join("elsewhere/.codex"))),
        Vec::<String>::new()
    );
}

#[test]
fn a_folder_that_cannot_be_read_is_an_error() {
    use std::os::unix::fs::PermissionsExt;
    let (_keep, root) = root();
    write(&root, "w/.codex/config.toml", "");
    let closed = root.join("w/.codex");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).expect("closed");
    // Root reads it anyway.
    if fs::read_dir(&closed).is_err() {
        let var = |_: &str| None;
        let place = Place {
            folder: &root.join("w"),
            home: &root.join("home"),
            var: &var,
            command: "codex",
        };
        assert!(Codex.trust_files(&place).is_err());
    }
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).expect("opened");
}

/// A linked worktree `<at>` of the git folder `<common>`.
fn worktree(root: &Path, at: &str, common: &str) {
    write(
        root,
        &format!("{common}/worktrees/w/HEAD"),
        "ref: refs/heads/w\n",
    );
    write(root, &format!("{common}/worktrees/w/commondir"), "../..\n");
    let gitdir = root.join(common).join("worktrees/w");
    write(
        root,
        &format!("{at}/.git"),
        &format!("gitdir: {}\n", gitdir.display()),
    );
}

#[test]
fn a_checkout_that_points_at_a_bare_folder_is_the_main_one() {
    let (_keep, root) = root();
    write(&root, "proj/.bare/HEAD", "ref: refs/heads/main\n");
    write(&root, "proj/.git", "gitdir: ./.bare\n");
    worktree(&root, "proj/feat", "proj/.bare");
    write(&root, "proj/feat/.codex/config.toml", "");
    write(&root, "proj/.codex/config.toml", "");
    write(&root, "proj/.codex/hooks.json", "{}");
    assert_eq!(
        found(&root, "proj/feat", None),
        [
            "proj/.codex/config.toml",
            "proj/.codex/hooks.json",
            "proj/feat/.codex/config.toml",
        ]
    );
}

#[test]
fn a_bare_repository_next_to_another_one_has_no_checkout() {
    let (_keep, root) = root();
    write(&root, "x/repo.git/HEAD", "ref: refs/heads/main\n");
    write(&root, "x/.git/HEAD", "ref: refs/heads/main\n");
    write(&root, "x/.codex/hooks.json", "{}");
    worktree(&root, "x/wt", "x/repo.git");
    write(&root, "x/wt/.codex/config.toml", "");
    assert_eq!(found(&root, "x/wt", None), ["x/wt/.codex/config.toml"]);
    // A pointer at some other folder does not make it one either.
    fs::remove_dir_all(root.join("x/.git")).expect("removed");
    write(&root, "x/other/HEAD", "ref: refs/heads/main\n");
    write(&root, "x/.git", "gitdir: ./other\n");
    assert_eq!(found(&root, "x/wt", None), ["x/wt/.codex/config.toml"]);
}
