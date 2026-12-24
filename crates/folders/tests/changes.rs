//! Finding files and showing Git changes in a view. What Git may run is tested with the daemon,
//! what stays private in `private_changes.rs`.
mod changes_support;

use changes_support::*;
use devbox_documents::EntryKind;
use devbox_folders::*;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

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
        std::fs::File::create(at.root.join("later")).expect("fixture file");
        assert!(paths(&find(&s, &view, "later").await).is_empty(), "kept");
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

    assert_eq!(paths(&find(&s, &view, "txt").await), ["kept.txt"]);

    // The next candidate fills the place of one that is left out.
    let query = FolderFind {
        view,
        query: "txt".into(),
        limit: 1,
    };
    assert_eq!(paths(&s.find(query).await.expect("find")), ["kept.txt"]);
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
    let file_read = s.read(file(&view, "file")).await;
    let below = s.read(file(&view, "folder/below")).await;
    let listed = s.tree(tree("folder")).await;
    let hidden = s.read(file(&view, "private/secret")).await;
    mode("folder", 0o400);
    let unsearchable = s.tree(tree("folder")).await;
    mode("", 0o000);
    let searched = s
        .find(FolderFind {
            view: view.clone(),
            query: String::new(),
            limit: 1,
        })
        .await;
    // Restored before anything can panic, so that the fixture can be removed.
    for relative in ["", "file", "folder", "private"] {
        mode(relative, 0o755);
    }
    assert_eq!(refusal(file_read), FoldersError::NoPermission);
    assert_eq!(refusal(below), FoldersError::NoPermission);
    assert_eq!(refusal(listed), FoldersError::NoPermission);
    assert_eq!(refusal(unsearchable), FoldersError::NoPermission);
    assert_eq!(refusal(searched), FoldersError::NoPermission);
    assert_eq!(refusal(hidden), FoldersError::EntryNotFound);
}

/// Names longer than one answer may carry: 5,000 of them, each some 3,500 bytes.
#[tokio::test]
async fn the_paths_of_one_list_of_changes_are_limited() {
    let at = fixture();
    repository(&at.root, &[]);
    // A configured filter, as Git LFS leaves on many PCs: Git is then asked about every name.
    git(&at.root, &["config", "filter.lfs.clean", "cat"]);
    write(&at.root, ".gitattributes", b"* filter=lfs\n");
    let deep = vec!["d".repeat(250); 14].join("/");
    std::fs::create_dir_all(at.root.join(&deep)).expect("folders");
    for i in 0..5_000 {
        std::fs::File::create(at.root.join(format!("{deep}/f{i:04}"))).expect("fixture file");
    }
    let s = FoldersService::new(Vec::new());
    let view = open(&s, &at.root).await;

    let listed = changes(&s, &view).await.expect("changes");
    let bytes: usize = listed.items.iter().map(|c| c.path.len()).sum();
    assert!(listed.truncated && !listed.items.is_empty());
    assert!(listed.items.iter().all(|c| c.filtered));
    assert!(bytes <= 1024 * 1024, "{bytes}");
}

/// 200 files, each below 110 folders of its own.
#[tokio::test]
async fn only_the_nearest_twenty_thousand_folders_are_searched() {
    let at = fixture();
    repository(&at.root, &[]);
    for i in 0..200 {
        let deep = vec!["d"; 109].join("/");
        write(&at.root, &format!("top{i:03}/{deep}/f"), b"");
    }
    let s = FoldersService::new(Vec::new());
    let view = open(&s, &at.root).await;

    let hits = find(&s, &view, "top199").await;
    assert!(hits.truncated);
    assert_eq!(paths(&hits)[0], "top199");
}

/// Neither has a content of its own to read, so the list says what it is.
#[tokio::test]
async fn a_new_link_and_an_added_submodule_say_what_they_are() {
    let at = fixture();
    repository(&at.root, &["kept.txt"]);
    let head = git(&at.root, &["rev-parse", "HEAD"]);
    let gitlink = format!("160000,{},module", head.trim());
    git(
        &at.root,
        &["update-index", "--add", "--cacheinfo", &gitlink],
    );
    std::fs::create_dir(at.root.join("module")).expect("folder");
    symlink("kept.txt", at.root.join("new-link")).expect("link");
    write(&at.root, "new.txt", b"new\n");
    let s = FoldersService::new(Vec::new());
    let view = open(&s, &at.root).await;

    let listed = changes(&s, &view).await.expect("changes");
    let flags: Vec<_> = listed
        .items
        .iter()
        .map(|c| (c.path.as_str(), c.link, c.submodule))
        .collect();
    assert_eq!(
        flags,
        [
            ("module", false, true),
            ("new-link", true, false),
            ("new.txt", false, false),
        ]
    );
}
