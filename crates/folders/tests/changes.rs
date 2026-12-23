//! Finding files and showing Git changes in a view. What Git may run is tested with the daemon.
use devbox_documents::EntryKind;
use devbox_folders::*;
use devbox_protocol::Fail;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

/// An owned temporary folder, its links resolved.
struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

fn fixture_in(parent: &Path) -> Fixture {
    let dir = tempfile::tempdir_in(parent).expect("fixture");
    let root = dir.path().canonicalize().expect("fixture");
    Fixture { _dir: dir, root }
}

fn fixture() -> Fixture {
    fixture_in(&std::env::temp_dir())
}

fn write(root: &Path, relative: &str, bytes: &[u8]) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("fixture folder");
    std::fs::write(path, bytes).expect("fixture file");
}

/// Setup Git that takes nothing from the user's settings or environment.
fn git(dir: &Path, args: &[&str]) -> String {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir).args(args);
    for (key, _) in std::env::vars_os() {
        if key.as_encoded_bytes().starts_with(b"GIT_") {
            command.env_remove(key);
        }
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid");
    let output = command.output().expect("start fixture Git");
    assert!(output.status.success(), "fixture git {args:?}");
    String::from_utf8(output.stdout).expect("Git output")
}

/// A repository with `files` committed.
fn repository(root: &Path, files: &[&str]) {
    git(root, &["init", "-q", "-b", "main"]);
    for file in files {
        write(root, file, b"one\n");
    }
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "--allow-empty", "-m", "first"]);
}

async fn open(s: &FoldersService, path: &Path) -> String {
    s.open(path.to_path_buf()).await.expect("open").id
}

async fn find(s: &FoldersService, view: &str, query: &str) -> FolderHits {
    let query = FolderFind {
        view: view.into(),
        query: query.into(),
        limit: 200,
    };
    s.find(query).await.expect("find")
}

fn paths(hits: &FolderHits) -> Vec<&str> {
    hits.items.iter().map(|hit| hit.path.as_str()).collect()
}

async fn changes(s: &FoldersService, view: &str) -> Result<FolderChanges> {
    s.changes(FolderViewRef { view: view.into() }).await
}

async fn changed(s: &FoldersService, view: &str) -> Vec<(String, FolderChangeStatus)> {
    let listed = changes(s, view).await.expect("changes");
    listed
        .items
        .into_iter()
        .map(|c| (c.path, c.status))
        .collect()
}

fn file(view: &str, path: &str) -> FolderFileQuery {
    FolderFileQuery {
        view: view.into(),
        path: path.into(),
    }
}

async fn patch(s: &FoldersService, view: &str, path: &str) -> Result<FolderPatch> {
    s.patch(file(view, path)).await
}

fn refusal<T>(result: Result<T>) -> FoldersError {
    match result {
        Err(Fail::Domain(error)) => error,
        Err(Fail::Internal(message)) => panic!("internal: {message}"),
        Ok(_) => panic!("was not refused"),
    }
}

#[tokio::test]
async fn finds_tracked_and_new_files_but_not_ignored_ones() {
    let at = fixture();
    write(&at.root, ".gitignore", b"ignored.txt\n");
    repository(&at.root, &["src/tracked.txt"]);
    write(&at.root, "src/new.txt", b"new\n");
    write(&at.root, "ignored.txt", b"ignored\n");
    let s = FoldersService::new(Vec::new());
    let view = open(&s, &at.root).await;

    let hits = find(&s, &view, "txt").await;
    assert_eq!(paths(&hits), ["src/new.txt", "src/tracked.txt"]);
    assert!(!hits.truncated);
    assert_eq!(
        paths(&find(&s, &view, "").await),
        [".gitignore", "src", "src/new.txt", "src/tracked.txt"]
    );
    let few = FolderFind {
        view: view.clone(),
        query: "tracked".into(),
        limit: 1,
    };
    assert_eq!(
        paths(&s.find(few.clone()).await.expect("find")),
        ["src/tracked.txt"]
    );
    for limit in [0, 201] {
        let query = FolderFind {
            limit,
            ..few.clone()
        };
        assert_eq!(refusal(s.find(query).await), FoldersError::InvalidInput);
    }

    // The list of the view searched last is kept; another view replaces it.
    write(&at.root, "late.txt", b"late\n");
    assert!(paths(&find(&s, &view, "late").await).is_empty());
    let other = fixture();
    find(&s, &open(&s, &other.root).await, "").await;
    assert_eq!(paths(&find(&s, &view, "late").await), ["late.txt"]);
}

#[tokio::test]
async fn finds_files_without_git() {
    let at = fixture();
    for path in [
        "b.txt",
        "deep/er/a.txt",
        ".hidden.txt",
        ".config/in.txt",
        "private/secret.txt",
        "locked/unseen.txt",
    ] {
        write(&at.root, path, b"x\n");
    }
    symlink("b.txt", at.root.join("link.txt")).expect("link");
    symlink("deep", at.root.join("linked")).expect("link");
    let locked = at.root.join("locked");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).expect("mode");
    let s = FoldersService::new(vec![at.root.join("private")]);
    let view = open(&s, &at.root).await;

    let hits = find(&s, &view, "txt").await;
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).expect("mode");
    // Root reads a locked folder too.
    if at.root.metadata().expect("fixture").uid() != 0 {
        assert_eq!(paths(&hits), ["b.txt", "deep/er/a.txt"]);
    }
    assert!(!hits.truncated);
}

#[tokio::test]
async fn folders_come_from_found_paths() {
    let at = fixture();
    write(&at.root, "outer/inner/file", b"x\n");
    std::fs::create_dir(at.root.join("empty")).expect("folder");
    let s = FoldersService::new(Vec::new());
    let view = open(&s, &at.root).await;

    let hits = find(&s, &view, "").await;
    let kinds: Vec<_> = hits
        .items
        .iter()
        .map(|h| (h.path.as_str(), h.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("outer", EntryKind::Directory),
            ("outer/inner", EntryKind::Directory),
            ("outer/inner/file", EntryKind::File),
        ]
    );
    assert_eq!(paths(&find(&s, &view, "inner").await)[0], "outer/inner");
}

#[tokio::test]
async fn a_huge_folder_stops_at_twenty_thousand_files() {
    let plain = fixture();
    let repo = fixture();
    repository(&repo.root, &[]);
    let s = FoldersService::new(Vec::new());
    for at in [&plain, &repo] {
        for i in 0..20_000 {
            std::fs::File::create(at.root.join(format!("f{i}"))).expect("fixture file");
        }
        let view = open(&s, &at.root).await;
        assert!(!find(&s, &view, "f1").await.truncated);
        std::fs::File::create(at.root.join("one-more")).expect("fixture file");
        // Another view drops the kept list.
        let other = fixture();
        find(&s, &open(&s, &other.root).await, "").await;
        assert!(find(&s, &view, "f1").await.truncated);
    }
}

#[tokio::test]
async fn links_and_deleted_files_are_not_found() {
    let at = fixture();
    repository(&at.root, &["kept.txt", "gone.txt"]);
    symlink("kept.txt", at.root.join("link.txt")).expect("link");
    let head = git(&at.root, &["rev-parse", "HEAD"]);
    let gitlink = format!("160000,{},module.txt", head.trim());
    git(
        &at.root,
        &["update-index", "--add", "--cacheinfo", &gitlink],
    );
    std::fs::create_dir(at.root.join("module.txt")).expect("folder");
    git(&at.root, &["add", "link.txt"]);
    std::fs::remove_file(at.root.join("gone.txt")).expect("remove");
    let s = FoldersService::new(Vec::new());
    let view = open(&s, &at.root).await;

    // The next candidate fills the place of one that is left out.
    let query = FolderFind {
        view,
        query: "txt".into(),
        limit: 1,
    };
    assert_eq!(paths(&s.find(query).await.expect("find")), ["kept.txt"]);
}

#[tokio::test]
async fn private_folders_are_not_shown_as_changes() {
    let at = fixture();
    let data = ".local/share/devbox";
    repository(
        &at.root,
        &["mine.txt", ".local/share/devbox/state.db", ".local/other"],
    );
    write(&at.root, "mine.txt", b"changed\n");
    write(&at.root, &format!("{data}/state.db"), b"secret\n");
    write(&at.root, &format!("{data}/new.db"), b"secret\n");
    let s = FoldersService::new(vec![at.root.join(data)]);
    let view = open(&s, &at.root).await;

    assert_eq!(
        changed(&s, &view).await,
        [("mine.txt".to_owned(), FolderChangeStatus::Modified)]
    );
    assert!(paths(&find(&s, &view, "db").await).is_empty());
    for path in [
        ".local/share/devbox/state.db",
        ".local/share/devbox/new.db",
        data,
        ".local/share",
        ".local",
    ] {
        assert_eq!(
            refusal(patch(&s, &view, path).await),
            FoldersError::EntryNotFound,
            "{path}"
        );
    }
    for path in ["", ".", "mine.txt/.."] {
        assert_eq!(
            refusal(patch(&s, &view, path).await),
            FoldersError::InvalidInput,
            "{path:?}"
        );
    }
    let shown = patch(&s, &view, "mine.txt").await.expect("patch");
    assert!(shown.patch.contains("+changed") && !shown.missing);

    // Also once the private files are gone from disk.
    std::fs::remove_dir_all(at.root.join(".local")).expect("remove");
    assert_eq!(changed(&s, &view).await.len(), 2);
    for path in [".local/share/devbox/state.db", ".local/share", ".local"] {
        assert_eq!(
            refusal(patch(&s, &view, path).await),
            FoldersError::EntryNotFound,
            "{path}"
        );
    }
    let gone = patch(&s, &view, ".local/other").await.expect("patch");
    assert!(gone.patch.contains("-one"));
}

#[tokio::test]
async fn a_patch_answers_deleted_and_new_files_and_says_why_it_cannot() {
    let at = fixture();
    repository(&at.root, &["folder/gone.txt", "big.txt", "latin.txt"]);
    std::fs::remove_dir_all(at.root.join("folder")).expect("remove");
    write(&at.root, "big.txt", &b"line of text\n".repeat(700_000));
    write(&at.root, "latin.txt", &[b'a', 0xff, b'\n']);
    write(&at.root, "new.txt", b"new\n");
    let inner = at.root.join("inner");
    std::fs::create_dir(&inner).expect("folder");
    repository(&inner, &["file"]);
    let s = FoldersService::new(Vec::new());
    let view = open(&s, &at.root).await;

    let listed = changes(&s, &view).await.expect("changes");
    let flags: Vec<_> = listed
        .items
        .iter()
        .map(|c| (c.path.as_str(), c.status, c.repository, c.filtered))
        .collect();
    use FolderChangeStatus::{Deleted, Modified, Untracked};
    assert_eq!(
        flags,
        [
            ("big.txt", Modified, false, false),
            ("folder/gone.txt", Deleted, false, false),
            ("inner", Untracked, true, false),
            ("latin.txt", Modified, false, false),
            ("new.txt", Untracked, false, false),
        ]
    );
    let gone = patch(&s, &view, "folder/gone.txt").await.expect("patch");
    assert!(gone.patch.contains("-one") && !gone.truncated);
    assert_eq!(patch(&s, &view, "new.txt").await.expect("patch").patch, "");
    assert_eq!(
        refusal(patch(&s, &view, "big.txt").await),
        FoldersError::DiffTooLarge
    );
    assert_eq!(
        refusal(patch(&s, &view, "latin.txt").await),
        FoldersError::DiffNotText
    );

    // Git's own failure, without its words.
    write(&at.root, ".git/index", b"broken");
    assert_eq!(refusal(changes(&s, &view).await), FoldersError::GitFailed);
}

#[tokio::test]
async fn a_folder_without_git_has_no_changes() {
    let at = fixture();
    write(&at.root, "a.txt", b"a\n");
    let s = FoldersService::new(Vec::new());
    let view = open(&s, &at.root).await;

    assert_eq!(refusal(changes(&s, &view).await), FoldersError::NotRepo);
    assert_eq!(
        refusal(patch(&s, &view, "a.txt").await),
        FoldersError::NotRepo
    );
}

#[tokio::test]
async fn what_may_not_be_read_says_so() {
    let at = fixture();
    write(&at.root, "file", b"x\n");
    write(&at.root, "folder/below", b"x\n");
    write(&at.root, "private/secret", b"x\n");
    if at.root.metadata().expect("fixture").uid() == 0 {
        eprintln!("skipped: root reads everything");
        return;
    }
    let s = FoldersService::new(vec![at.root.join("private")]);
    let view = open(&s, &at.root).await;
    let mode = |relative: &str, mode| {
        let permissions = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(at.root.join(relative), permissions).expect("mode");
    };
    let tree = |dir: &str| FolderTreeQuery {
        view: view.clone(),
        dir: dir.into(),
        show_hidden: false,
        cursor: None,
    };
    for relative in ["file", "folder", "private"] {
        mode(relative, 0o000);
    }
    let answers = [
        refusal(s.read(file(&view, "file")).await),
        refusal(s.read(file(&view, "folder/below")).await),
        refusal(s.tree(tree("folder")).await),
    ];
    let hidden = refusal(s.read(file(&view, "private/secret")).await);
    mode("folder", 0o400);
    let unsearchable = refusal(s.tree(tree("folder")).await);
    mode("", 0o000);
    let searched = refusal(
        s.find(FolderFind {
            view: view.clone(),
            query: String::new(),
            limit: 1,
        })
        .await,
    );
    for relative in ["", "file", "folder", "private"] {
        mode(relative, 0o755);
    }
    assert!(
        answers.iter().all(|a| *a == FoldersError::NoPermission),
        "{answers:?}"
    );
    assert_eq!(unsearchable, FoldersError::NoPermission);
    assert_eq!(searched, FoldersError::NoPermission);
    assert_eq!(hidden, FoldersError::EntryNotFound);
}

/// WSL mounts the root a second time, with the same files under it and no link on the way.
#[tokio::test]
async fn the_second_mount_of_the_root_hides_the_same_changes() {
    // Not under `/tmp`, which is a file system of its own that the second mount does not have.
    let at = fixture_in(Path::new(env!("CARGO_TARGET_TMPDIR")));
    let again = Path::new("/mnt/wslg/distro").join(at.root.strip_prefix("/").expect("absolute"));
    let identity = |p: &Path| std::fs::metadata(p).map(|m| (m.dev(), m.ino())).ok();
    if identity(&again) != identity(&at.root) {
        eprintln!("skipped: no second mount of the root at /mnt/wslg/distro");
        return;
    }
    repository(&at.root, &["mine.txt", "holder/private/state.db"]);
    write(&at.root, "mine.txt", b"changed\n");
    write(&at.root, "holder/private/state.db", b"secret\n");
    write(&at.root, "holder/private/new.db", b"secret\n");
    let s = FoldersService::new(vec![at.root.join("holder/private")]);
    let view = open(&s, &again).await;

    assert_eq!(
        changed(&s, &view).await,
        [("mine.txt".to_owned(), FolderChangeStatus::Modified)]
    );
    assert!(paths(&find(&s, &view, "db").await).is_empty());
    for path in [
        "holder/private/state.db",
        "holder/private/new.db",
        "holder/private",
        "holder",
    ] {
        assert_eq!(
            refusal(patch(&s, &view, path).await),
            FoldersError::EntryNotFound,
            "{path}"
        );
    }
}
