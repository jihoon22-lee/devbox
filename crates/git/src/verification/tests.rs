use super::*;
use std::{fs, os::unix::fs::symlink, process::Command};

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").expect("PATH"))
        .env("HOME", root.parent().expect("private home"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "maintenance.auto=false",
            "-c",
            "gc.auto=0",
        ])
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .expect("owned Git repository");
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("Git output")
        .trim_end()
        .to_owned()
}

fn repo() -> tempfile::TempDir {
    let owned = tempfile::tempdir().expect("fixture");
    let root = owned.path().join("source");
    fs::create_dir_all(root.join("src/nested")).expect("worktree");
    git(&root, &["init", "--quiet", "--template="]);
    fs::write(root.join("main file"), b"one").expect("initial content");
    fs::write(root.join("src/nested/file"), b"tracked").expect("second file");
    git(&root, &["add", "."]);
    git(&root, &["commit", "--quiet", "-m", "initial"]);
    owned
}

async fn snapshot(path: &Path) -> WorktreeSnapshot {
    capture(path).await.expect("complete comparable snapshot")
}

#[tokio::test]
async fn a_subdirectory_uses_the_entire_worktree_and_distinguishes_the_index() {
    let owned = repo();
    let root = owned.path().join("source");
    let nested = root.join("src/nested");
    let clean = snapshot(&nested).await;
    assert_eq!(clean, snapshot(&root).await);
    assert_eq!(clean.head, git(&root, &["rev-parse", "HEAD"]));
    fs::write(root.join("main file"), b"two").expect("same size");
    let edit = snapshot(&nested).await;
    assert_eq!(edit.head, clean.head);
    assert_eq!(edit.index, clean.index);
    assert_ne!(edit.changes, clean.changes);
    git(&root, &["add", "main file"]);
    let staged = snapshot(&nested).await;
    assert_eq!(staged.head, edit.head);
    assert_ne!(staged.index, edit.index);
    fs::write(root.join("main file"), b"six").expect("second edit");
    let both = snapshot(&nested).await;
    assert_eq!(both.index, staged.index);
    assert_ne!(both.changes, staged.changes);
    fs::write(root.join("main file"), b"two").expect("same content again");
    // Replacing a clean file can invalidate metadata evidence even if its original bytes return.
    let restored = snapshot(&nested).await;
    assert_eq!(restored.head, staged.head);
    assert_eq!(restored.index, staged.index);
}

#[tokio::test]
async fn the_index_changes_even_when_the_same_file_is_still_dirty_with_the_same_bytes() {
    let owned = repo();
    let root = owned.path().join("source");
    let path = root.join("main file");
    let stage = |value: &str| {
        fs::write(&path, value).expect("staged version");
        git(&root, &["add", "main file"]);
        fs::write(&path, b"same disk content").expect("worktree version");
    };
    stage("staged A");
    let a = snapshot(&root).await;
    stage("staged B");
    let b = snapshot(&root).await;
    assert_eq!(a.changes, b.changes);
    assert_ne!(a.index, b.index);
    assert_eq!(a.worktree, b.worktree);
}

#[tokio::test]
async fn new_files_are_hashed_by_content_without_disclosing_their_names_or_contents() {
    let owned = repo();
    let root = owned.path().join("source");
    let before = snapshot(&root).await;
    let new = root.join("private-name");
    fs::write(&new, b"private one").expect("new file");
    let first = snapshot(&root).await;
    fs::write(&new, b"private two").expect("same length");
    let second = snapshot(&root).await;
    assert_eq!(before.index, first.index);
    assert_ne!(before.changes, first.changes);
    assert_ne!(first.changes, second.changes);
    for value in [&second.worktree, &second.index, &second.changes] {
        assert_eq!(value.len(), 64);
        assert!(value.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }
    fs::remove_file(&new).expect("remove new file");
    assert_eq!(snapshot(&root).await, before);
}

#[tokio::test]
async fn linked_worktrees_share_history_but_not_identity() {
    let owned = repo();
    let root = owned.path().join("source");
    git(
        &root,
        &["worktree", "add", "-q", "--detach", "../other", "HEAD"],
    );
    let a = snapshot(&root).await;
    let b = snapshot(&owned.path().join("other/src")).await;
    assert_eq!(a.head, b.head);
    assert_eq!(a.index, b.index);
    assert_ne!(a.worktree, b.worktree);
}

#[tokio::test]
async fn unknown_is_safer_than_following_a_link_or_guessing_a_name() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    let owned = repo();
    let root = owned.path().join("source");
    let alias = owned.path().join("alias");
    symlink(&root, &alias).expect("directory link");
    assert!(capture(&alias.join("src")).await.is_none());
    symlink("../alias/main file", root.join("link")).expect("file link");
    assert!(capture(&root).await.is_none());
    fs::remove_file(root.join("link")).expect("owned link");
    fs::write(root.join(OsString::from_vec(vec![b'x', 0xff])), b"x").expect("non-UTF8 name");
    assert!(capture(&root).await.is_none());
}

#[tokio::test]
async fn missing_hidden_or_oversized_inputs_are_never_accepted_as_clean() {
    let owned = repo();
    let root = owned.path().join("source");
    assert!(capture(&root.join("absent")).await.is_none());
    git(&root, &["update-index", "--assume-unchanged", "main file"]);
    fs::write(root.join("main file"), b"hidden").expect("hidden edit");
    assert!(capture(&root).await.is_none());
    fs::remove_file(root.join("main file")).expect("hidden removal");
    assert!(capture(&root).await.is_none());
    git(
        &root,
        &["update-index", "--no-assume-unchanged", "main file"],
    );
    let removed = snapshot(&root).await;
    git(&root, &["restore", "main file"]);
    assert_ne!(snapshot(&root).await.changes, removed.changes);
    fs::File::create(root.join("main file"))
        .expect("large file")
        .set_len(MAX_FILE + 1)
        .expect("sparse");
    assert!(capture(&root).await.is_none());
}

#[tokio::test]
async fn tracked_removals_and_moves_are_observed_without_guessing_about_missing_files() {
    let owned = repo();
    let root = owned.path().join("source");
    let tracked = root.join("main file");
    let original = snapshot(&root).await;
    fs::remove_file(&tracked).expect("working copy deletion");
    let removed = snapshot(&root).await;
    assert_eq!(original.index, removed.index);
    assert_ne!(original.changes, removed.changes);
    assert_eq!(removed, snapshot(&root).await);
    git(&root, &["add", "-u"]);
    let staged = snapshot(&root).await;
    assert_ne!(removed.index, staged.index);
    assert_ne!(removed.changes, staged.changes);
    assert!(
        capture_between(&root, || fs::write(&tracked, b"one").expect("recreated"))
            .await
            .is_none()
    );
    assert_ne!(capture(&root).await.as_ref(), Some(&staged));
    fs::rename(&tracked, root.join("new path")).expect("move");
    git(&root, &["add", "new path"]);
    assert_eq!(
        git(&root, &["diff", "--cached", "--name-status", "-M"]),
        "R100\tmain file\tnew path"
    );
    let moved = snapshot(&root).await;
    assert_ne!(staged.index, moved.index);
    assert_ne!(staged.changes, moved.changes);
    fs::write(root.join("new path"), b"NEW").expect("edit moved file");
    assert_ne!(snapshot(&root).await.changes, moved.changes);
    symlink("absent", &tracked).expect("dangling symlink");
    assert!(capture(&root).await.is_none());
}

#[tokio::test]
async fn observed_binary_assets_are_compared_as_bytes() {
    let owned = repo();
    let root = owned.path().join("source");
    let asset = root.join("asset.png");
    fs::write(&asset, [0x89, 0x50, 0x4e, 0x47, 0x00, 0xfe]).expect("binary file");
    let first = snapshot(&root).await;
    assert_eq!(first, snapshot(&root).await);
    fs::write(&asset, [0x89, 0x50, 0x4e, 0x47, 0x00, 0xff]).expect("binary edit");
    assert_ne!(snapshot(&root).await.changes, first.changes);
    git(&root, &["add", "asset.png"]);
    let staged = snapshot(&root).await;
    assert_ne!(staged.index, first.index);
    fs::remove_file(asset).expect("remove staged addition");
    let deleted = snapshot(&root).await;
    assert_eq!(staged.index, deleted.index);
    assert_ne!(staged.changes, deleted.changes);
}

#[tokio::test]
async fn a_deleted_file_must_still_be_absent_even_if_git_ignores_its_replacement() {
    let owned = repo();
    let root = owned.path().join("source");
    let name = root.join("main file");
    git(&root, &["rm", "-q", "main file"]);
    fs::create_dir_all(root.join(".git/info")).expect("private excludes");
    fs::write(root.join(".git/info/exclude"), b"/main file\n").expect("ignored replacement");
    let removed = snapshot(&root).await;
    let before = git(&root, &["status", "--porcelain=v2", "--no-renames"]);
    let changed = capture_between(&root, || {
        fs::write(&name, b"restored").expect("replacement")
    })
    .await;
    assert!(changed.is_none());
    assert_eq!(
        before,
        git(&root, &["status", "--porcelain=v2", "--no-renames"])
    );
    assert!(capture(&root).await.is_none());
    fs::remove_file(&name).expect("remove replacement");
    assert_eq!(snapshot(&root).await, removed);
    symlink("does-not-exist", name).expect("ignored dangling link");
    assert!(capture(&root).await.is_none());
}

#[tokio::test]
async fn deleted_paths_cannot_cross_links_or_claim_a_non_regular_original() {
    let owned = repo();
    let root = owned.path().join("source");
    let nested = root.join("src/nested");
    fs::remove_dir_all(&nested).expect("delete owned subfolder");
    let _removed = snapshot(&root).await;
    symlink("absent", &nested).expect("dangling parent");
    let dir = directory(&root).expect("open worktree");
    assert!(stamp_at(&dir, "src/nested/file").is_none());
    assert!(capture(&root).await.is_none());
    fs::remove_file(&nested).expect("remove parent link");
    git(&root, &["restore", "src"]);
    symlink("main file", root.join("alias")).expect("link");
    git(&root, &["add", "alias"]);
    git(&root, &["commit", "-qm", "tracked link"]);
    git(&root, &["rm", "-q", "alias"]);
    assert!(capture(&root).await.is_none());
}

#[test]
fn a_missing_name_needs_both_git_deletion_evidence_and_the_expected_index_state() {
    let owned = repo();
    let root = owned.path().join("source");
    let dir = directory(&root).expect("worktree");
    let until = Instant::now() + DEADLINE;
    let absent = "absent".to_owned();
    let index = format!("H 100644 {} 0\tabsent\0", "a".repeat(40));
    assert!(tracked(&dir, index.as_bytes(), &[], until).is_none());
    let paths = [(absent.clone(), ".D".into())];
    assert!(tracked(&dir, b"", &paths, until).is_none());
    assert!(tracked(&dir, index.as_bytes(), &paths, until).is_some());
    let staged = [(absent.clone(), "D.".into())];
    assert!(tracked(&dir, index.as_bytes(), &staged, until).is_none());
    for status in ["?", ".M", "A."] {
        let paths = [(absent.clone(), status.into())];
        assert!(hash_files(&dir, &paths, [0; 32], until).is_none());
    }
    assert!(!valid_modes("D.", "160000", "000000", "000000"));
    assert!(!valid_modes(".D", "100644", "120000", "000000"));
    assert!(!valid_modes(".D", "100644", "100644", "100644"));
    assert!(!valid_modes(".M", "100644", "100644", "000000"));
    assert!(valid_modes("MD", "100644", "100755", "000000"));
}

#[tokio::test]
async fn an_incomplete_listing_cannot_create_evidence() {
    let owned = repo();
    let root = owned.path().join("source");
    for n in 0..=MAX_CHANGED {
        fs::write(root.join(format!("new-{n}")), b"x").expect("file");
    }
    assert!(capture(&root).await.is_none());
}

#[tokio::test]
async fn an_edit_during_capture_invalidates_it_even_if_the_path_is_still_modified() {
    let owned = repo();
    let root = owned.path().join("source");
    let path = root.join("main file");
    fs::write(&path, b"two").expect("first");
    let observed = capture_between(&root, || fs::write(&path, b"six").expect("changed")).await;
    assert!(observed.is_none());
    let observed = capture_between(&root, || {
        git(&root, &["add", "main file"]);
    })
    .await;
    assert!(observed.is_none());
}

#[tokio::test]
async fn repository_hooks_and_filter_drivers_are_not_run_and_the_index_is_untouched() {
    let owned = repo();
    let root = owned.path().join("source");
    let index = fs::read(root.join(".git/index")).expect("read index");
    let marker = owned.path().join("unexpected");
    let script = format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker.display());
    let helper = owned.path().join("helper");
    devbox_test_support::write_executable(&helper, &script);
    let hook = root.join(".git/hooks/post-index-change");
    fs::create_dir_all(hook.parent().expect("hooks")).expect("owned hooks");
    devbox_test_support::write_executable(&hook, &script);
    for setting in [
        "core.fsmonitor",
        "filter.owned.clean",
        "filter.owned.process",
    ] {
        git(
            &root,
            &["config", setting, helper.to_str().expect("fixture path")],
        );
    }
    fs::write(root.join(".gitattributes"), b"* filter=owned\n").expect("filter selection");
    fs::write(root.join("main file"), b"changed").expect("edit");
    let _ = capture(&root).await;
    assert!(!marker.exists());
    assert_eq!(
        fs::read(root.join(".git/index")).expect("read index"),
        index
    );
}

#[tokio::test]
async fn normalized_text_is_not_equivalent_to_the_bytes_passed_to_the_shell() {
    use std::os::unix::fs::PermissionsExt;
    let owned = repo();
    let root = owned.path().join("source");
    fs::write(root.join(".gitattributes"), b"*.sh text eol=lf\n").expect("normalize");
    let script = root.join("check.sh");
    fs::write(&script, b"#!/bin/sh\nexit 0\n").expect("unix script");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("mode");
    git(&root, &["add", "."]);
    git(&root, &["commit", "--quiet", "-m", "normalized files"]);
    let unix = snapshot(&root).await;
    fs::write(&script, b"#!/bin/sh\r\nexit 0\r\n").expect("CRLF");
    assert_ne!(capture(&root).await.as_ref(), Some(&unix));
    git(&root, &["add", "check.sh"]);
    assert_eq!(git(&root, &["status", "--porcelain=v2"]), "");
    let crlf = snapshot(&root).await;
    assert_eq!(crlf.index, unix.index);
    assert_eq!(crlf.head, unix.head);
    assert_ne!(crlf.changes, unix.changes);
}

#[tokio::test]
async fn restoring_a_clean_files_mtime_does_not_hide_a_same_size_edit() {
    let owned = repo();
    let root = owned.path().join("source");
    let path = root.join("main file");
    let before = snapshot(&root).await;
    let original = path
        .metadata()
        .expect("metadata")
        .modified()
        .expect("mtime");
    git(&root, &["config", "core.trustctime", "false"]);
    fs::write(&path, b"six").expect("same size edit");
    fs::File::options()
        .write(true)
        .open(&path)
        .expect("owned file")
        .set_modified(original)
        .expect("restore time");
    assert_ne!(capture(&root).await.as_ref(), Some(&before));
}

#[tokio::test]
async fn cancelling_the_waiter_keeps_its_permit_until_the_disk_worker_exits() {
    static SLOT: Semaphore = Semaphore::const_new(1);
    let (signal, started) = tokio::sync::oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let task = tokio::spawn(async move {
        let lease = Lease::new(
            SLOT.acquire().await.expect("slot"),
            Instant::now() + DEADLINE,
        );
        lease
            .blocking(move |_| {
                signal.send(()).expect("started");
                wait.recv_timeout(DEADLINE).ok()
            })
            .await
    });
    started.await.expect("worker entered");
    task.abort();
    let _ = task.await;
    assert!(SLOT.try_acquire().is_err());
    release.send(()).expect("release worker");
    let permit = tokio::time::timeout(DEADLINE, SLOT.acquire())
        .await
        .expect("released")
        .expect("slot");
    let expired = Lease::new(permit, Instant::now());
    let read: Option<()> = expired.blocking(|_| panic!("expired read")).await;
    assert!(read.is_none());
}

#[tokio::test]
async fn a_capture_rejects_a_replaced_worktree_and_a_growing_file() {
    let owned = repo();
    let root = owned.path().join("source");
    let path = root.join("new");
    fs::write(&path, b"file").expect("new");
    assert!(
        capture_between(&root, || fs::write(&path, b"longer file").expect("grew"))
            .await
            .is_none()
    );
    assert!(
        capture_between(&root, || {
            fs::rename(&root, owned.path().join("previous")).expect("move");
            fs::create_dir(&root).expect("replacement");
        })
        .await
        .is_none()
    );
}
