use devbox_documents::{EntryKind, ReadOnlyReason};
use devbox_folders::*;
use devbox_protocol::Fail;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// An owned temporary folder, its links resolved.
struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("fixture");
    let root = dir.path().canonicalize().expect("fixture");
    Fixture { _dir: dir, root }
}

fn folder(at: &Fixture, name: &str) -> PathBuf {
    let path = at.root.join(name);
    std::fs::create_dir_all(&path).expect("fixture folder");
    path
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::write(path, bytes).expect("fixture file");
}

fn service() -> Arc<FoldersService> {
    FoldersService::new(Vec::new())
}

async fn open(s: &FoldersService, path: &Path) -> FolderView {
    s.open(path.to_path_buf()).await.expect("open")
}

fn query(view: &FolderView, dir: &str) -> FolderTreeQuery {
    FolderTreeQuery {
        view: view.id.clone(),
        dir: dir.into(),
        show_hidden: false,
        cursor: None,
    }
}

async fn tree(s: &FoldersService, view: &FolderView, dir: &str) -> Result<FolderTree> {
    s.tree(query(view, dir)).await
}

async fn read(s: &FoldersService, view: &FolderView, path: &str) -> Result<FolderFile> {
    s.read(FolderFileQuery {
        view: view.id.clone(),
        path: path.into(),
    })
    .await
}

fn names(tree: &FolderTree) -> Vec<&str> {
    tree.entries.iter().map(|e| e.name.as_str()).collect()
}

fn refusal<T>(result: Result<T>) -> FoldersError {
    match result {
        Err(Fail::Domain(error)) => error,
        Err(Fail::Internal(message)) => panic!("internal: {message}"),
        Ok(_) => panic!("was not refused"),
    }
}

#[tokio::test]
async fn links_are_listed_but_never_followed() {
    let at = fixture();
    let inside = folder(&at, "work");
    let outside = folder(&at, "outside");
    write(&outside.join("secret"), b"outside\n");
    folder(&at, "work/a");
    write(&inside.join("x"), b"inside\n");
    symlink(outside.join("secret"), inside.join("file-link")).expect("link");
    symlink(&outside, inside.join("folder-link")).expect("link");
    symlink("/proc/self/root", inside.join("proc-link")).expect("link");
    symlink("x", inside.join("inner-link")).expect("link");
    let s = service();
    let view = open(&s, &inside).await;

    let listed = tree(&s, &view, "").await.expect("tree");
    assert_eq!(
        names(&listed),
        [
            "a",
            "file-link",
            "folder-link",
            "inner-link",
            "proc-link",
            "x"
        ]
    );
    for entry in &listed.entries {
        let expected = match entry.name.as_str() {
            "a" => EntryKind::Directory,
            "x" => EntryKind::File,
            _ => EntryKind::Symlink,
        };
        assert_eq!(entry.kind, expected, "{}", entry.name);
    }
    for path in [
        "file-link",
        "inner-link",
        "folder-link",
        "folder-link/secret",
        "proc-link/etc/hostname",
        "missing",
        "a",
        "x/below",
    ] {
        assert_eq!(
            refusal(read(&s, &view, path).await),
            FoldersError::EntryNotFound,
            "{path}"
        );
    }
    for dir in ["folder-link", "proc-link", "proc-link/etc", "x", "missing"] {
        assert_eq!(
            refusal(tree(&s, &view, dir).await),
            FoldersError::EntryNotFound,
            "{dir}"
        );
    }
    for path in [
        "a/../../x",
        "a/../x",
        "..",
        "./x",
        "a//x",
        "/etc",
        "x\0",
        "a/",
    ] {
        assert_eq!(
            refusal(read(&s, &view, path).await),
            FoldersError::InvalidInput,
            "{path:?}"
        );
        assert_eq!(
            refusal(tree(&s, &view, path).await),
            FoldersError::InvalidInput,
            "{path:?}"
        );
    }
    assert_eq!(
        refusal(read(&s, &view, "").await),
        FoldersError::InvalidInput
    );
    let file = read(&s, &view, "x").await.expect("file");
    assert_eq!(file.text.as_deref(), Some("inside\n"));
}

#[tokio::test]
async fn private_folders_are_absent_from_a_home_view() {
    let at = fixture();
    let home = folder(&at, "home");
    let data = folder(&at, "home/data");
    write(&data.join("db"), b"private\n");
    folder(&at, "home/.local/bin");
    write(&home.join(".local/bin/devbox"), b"private\n");
    write(&home.join(".local/bin/other"), b"mine\n");
    // Written through a link, as a moved state folder is.
    let real = folder(&at, "home/real-state");
    write(&real.join("log"), b"private\n");
    symlink(&real, home.join("state")).expect("link");
    folder(&at, "home/project/.git");
    write(&home.join("project/.git/config"), b"secret\n");
    write(&home.join("project/.env"), b"A=1\n");
    let s = FoldersService::new(vec![
        data.clone(),
        home.join("state"),
        home.join(".local/bin/devbox"),
    ]);
    let view = open(&s, &home).await;
    let all = |dir: &str| FolderTreeQuery {
        show_hidden: true,
        ..query(&view, dir)
    };

    let top = s.tree(all("")).await.expect("tree");
    // Neither the written path of a private folder nor the one its link resolves to.
    assert_eq!(names(&top), [".local", "project"]);
    let bin = s.tree(all(".local/bin")).await.expect("tree");
    assert_eq!(names(&bin), ["other"]);
    let project = s.tree(all("project")).await.expect("tree");
    assert_eq!(names(&project), [".env"]);
    // Hidden names show only when asked for.
    assert_eq!(
        names(&tree(&s, &view, "").await.expect("tree")),
        ["project"]
    );
    for dir in ["data", "real-state", "project/.git"] {
        assert_eq!(
            refusal(s.tree(all(dir)).await),
            FoldersError::EntryNotFound,
            "{dir}"
        );
    }
    for path in [
        "data/db",
        "real-state/log",
        "state/log",
        ".local/bin/devbox",
        "project/.git/config",
    ] {
        assert_eq!(
            refusal(read(&s, &view, path).await),
            FoldersError::EntryNotFound,
            "{path}"
        );
    }
    for private in [&data, &real] {
        assert_eq!(
            refusal(s.open(private.clone()).await),
            FoldersError::Private {
                path: private.display().to_string()
            }
        );
    }
}

#[tokio::test]
async fn a_replaced_or_removed_folder_is_gone() {
    let at = fixture();
    let s = service();
    let gone = |path: &Path| FoldersError::Gone {
        path: path.display().to_string(),
    };

    // Removed: the view is dropped with the answer.
    let removed = folder(&at, "removed");
    let view = open(&s, &removed).await;
    std::fs::remove_dir(&removed).expect("remove");
    assert_eq!(refusal(tree(&s, &view, "").await), gone(&removed));
    assert_eq!(refusal(tree(&s, &view, "").await), FoldersError::NotFound);
    assert_eq!(refusal(s.open(removed.clone()).await), gone(&removed));

    // Another folder under the same name.
    let replaced = folder(&at, "replaced");
    let view = open(&s, &replaced).await;
    std::fs::rename(&replaced, at.root.join("kept")).expect("move");
    folder(&at, "replaced");
    write(&replaced.join("new"), b"new\n");
    assert_eq!(refusal(read(&s, &view, "new").await), gone(&replaced));
    assert_ne!(open(&s, &replaced).await.id, view.id);

    // A link to the very same folder is not that folder.
    let linked = folder(&at, "linked");
    let view = open(&s, &linked).await;
    std::fs::rename(&linked, at.root.join("moved")).expect("move");
    symlink(at.root.join("moved"), &linked).expect("link");
    assert_eq!(refusal(tree(&s, &view, "").await), gone(&linked));
    assert_eq!(refusal(s.open(linked.clone()).await), gone(&linked));
}

#[tokio::test]
async fn the_least_recently_used_view_is_dropped() {
    let at = fixture();
    let s = service();
    let mut views = Vec::new();
    for i in 0..64 {
        views.push(open(&s, &folder(&at, &format!("f{i}"))).await);
    }
    // The first one is used again, so the second is now the oldest.
    tree(&s, &views[0], "").await.expect("tree");
    let again = open(&s, &at.root.join("f2")).await;
    assert_eq!(again.id, views[2].id);
    views.push(open(&s, &folder(&at, "f64")).await);

    for (i, view) in views.iter().enumerate() {
        let listed = tree(&s, view, "").await;
        if i == 1 {
            assert_eq!(refusal(listed), FoldersError::NotFound);
        } else {
            listed.unwrap_or_else(|_| panic!("view {i} was dropped"));
        }
    }
}

#[tokio::test]
async fn odd_files_do_not_block() {
    let at = fixture();
    let work = folder(&at, "work");
    let limit = devbox_documents::CODE_LIMIT;
    write(&work.join("large"), &vec![b'a'; limit as usize + 1]);
    write(&work.join("full"), &vec![b'a'; limit as usize]);
    write(&work.join("binary"), b"a\0b");
    // "한글" in EUC-KR.
    write(&work.join("euc-kr"), &[0xc7, 0xd1, 0xb1, 0xdb]);
    write(&work.join("empty"), b"");
    let fifo = work.join("fifo");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo");
    assert!(made.success());
    let s = service();
    let view = open(&s, &work).await;

    for (path, size, reason) in [
        ("large", limit + 1, ReadOnlyReason::TooLarge),
        ("binary", 3, ReadOnlyReason::Binary),
        ("euc-kr", 4, ReadOnlyReason::Encoding),
    ] {
        let file = read(&s, &view, path).await.expect(path);
        assert_eq!(
            (file.text, file.size, file.unreadable),
            (None, size, Some(reason)),
            "{path}"
        );
    }
    let full = read(&s, &view, "full").await.expect("full");
    assert_eq!(full.text.map(|t| t.len() as u64), Some(limit));
    let empty = read(&s, &view, "empty").await.expect("empty");
    assert_eq!(
        (empty.text.as_deref(), empty.size, empty.unreadable),
        (Some(""), 0, None)
    );
    let answered = tokio::time::timeout(Duration::from_secs(1), read(&s, &view, "fifo"))
        .await
        .expect("a FIFO answers at once");
    assert_eq!(refusal(answered), FoldersError::EntryNotFound);
    let listed = tree(&s, &view, "").await.expect("tree");
    assert!(!names(&listed).contains(&"fifo"));
}

#[tokio::test]
async fn a_listing_pages_by_name_and_notices_changes() {
    let at = fixture();
    let work = folder(&at, "work");
    for i in 0..600 {
        write(&work.join(format!("f{i:03}")), b"");
    }
    let s = service();
    let view = open(&s, &work).await;
    let page = |cursor: Option<FolderCursor>| FolderTreeQuery {
        cursor,
        ..query(&view, "")
    };

    let first = s.tree(page(None)).await.expect("first");
    let second = s
        .tree(page(first.next_cursor.clone()))
        .await
        .expect("second");
    let third = s
        .tree(page(second.next_cursor.clone()))
        .await
        .expect("third");
    assert_eq!(
        [
            first.entries.len(),
            second.entries.len(),
            third.entries.len()
        ],
        [256, 256, 88]
    );
    assert!(third.next_cursor.is_none());
    let all: Vec<String> = [&first, &second, &third]
        .iter()
        .flat_map(|t| t.entries.iter().map(|e| e.name.clone()))
        .collect();
    let expected: Vec<String> = (0..600).map(|i| format!("f{i:03}")).collect();
    assert_eq!(all, expected);

    write(&work.join("new"), b"");
    assert_eq!(
        refusal(s.tree(page(first.next_cursor)).await),
        FoldersError::StateChanged
    );
}

#[tokio::test]
async fn a_folder_with_too_many_entries_is_not_listed() {
    let at = fixture();
    let work = folder(&at, "work");
    for i in 0..=20_000 {
        std::fs::File::create(work.join(format!("f{i}"))).expect("fixture file");
    }
    let s = service();
    let view = open(&s, &work).await;
    assert_eq!(
        refusal(tree(&s, &view, "").await),
        FoldersError::LimitExceeded
    );
}

#[tokio::test]
async fn git_is_only_looked_for_at_the_folder_and_above_it() {
    let at = fixture();
    let plain = folder(&at, "plain");
    let repo = folder(&at, "repo/deep/er");
    folder(&at, "repo/.git");
    let s = service();
    assert!(open(&s, &repo).await.git);
    assert!(open(&s, &at.root.join("repo")).await.git);
    let view = open(&s, &plain).await;
    assert!(!view.git, "a fixture below a repository");
    assert_eq!(view.path, plain.display().to_string());
}
