use super::*;
use std::{fs, os::unix::fs::symlink, process::Command};

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").expect("PATH"))
        .env("HOME", root.parent().expect("owned home"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args([
            "-c",
            "user.name=Test",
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
        .expect("owned repository");
    assert!(out.status.success(), "{args:?}");
    String::from_utf8(out.stdout)
        .expect("output")
        .trim_end()
        .into()
}

fn repo() -> tempfile::TempDir {
    let owned = tempfile::tempdir().expect("owned");
    let root = owned.path().join("main");
    fs::create_dir_all(root.join("sub")).expect("root");
    git(&root, &["init", "--template=", "-b", "main"]);
    fs::write(root.join("sub/file"), "one\ntwo\nthree\n").expect("file");
    fs::write(root.join("old"), "before\n").expect("old");
    git(&root, &["add", "."]);
    git(&root, &["commit", "-m", "initial"]);
    owned
}

#[tokio::test]
async fn changes_are_pinned_to_one_index_and_worktree_including_untracked_bytes() {
    let owned = repo();
    let root = owned.path().join("main");
    let sub = root.join("sub");
    fs::write(sub.join("file"), "stage\n").expect("stage");
    git(&root, &["add", "sub/file"]);
    git(&root, &["mv", "old", "new name"]);
    fs::write(sub.join("file"), "one\nTWO\nthree\n").expect("edit");
    fs::write(sub.join("new"), "extra").expect("new");
    let state = inspect(&sub, Basis::Live("main"), Some("sub/file"))
        .await
        .expect("review");
    let file = &state.files["sub/file"];
    assert!(file.staged && file.unstaged);
    assert_eq!(file.edits.len(), 1);
    let edit = &file.edits[0];
    assert_eq!(
        (
            edit.old_start,
            edit.new_start,
            edit.old_count,
            edit.new_count
        ),
        (2, 2, 1, 1)
    );
    assert_eq!(state.files["new name"].old_path.as_deref(), Some("old"));
    assert!(state.files["sub/new"].untracked);
    let selected = state.selected.expect("contents");
    assert_eq!(selected.before.as_deref(), Some("one\ntwo\nthree\n"));
    assert_eq!(selected.current.as_deref(), Some("one\nTWO\nthree\n"));
    fs::write(sub.join("new"), "other").expect("same size");
    let next = inspect(&sub, Basis::Live("main"), None)
        .await
        .expect("new state");
    assert_ne!(state.expect, next.expect);
    git(&root, &["add", "sub/file"]);
    let staged = inspect(&sub, Basis::Live("main"), None)
        .await
        .expect("staged");
    assert_ne!(staged.expect, next.expect);
}

#[tokio::test]
async fn distinct_checkouts_share_a_repository_and_merge_base_but_not_a_worktree() {
    let owned = repo();
    let a = owned.path().join("main");
    let b = owned.path().join("topic");
    let base = git(&a, &["rev-parse", "HEAD"]);
    git(
        &a,
        &[
            "worktree",
            "add",
            "-b",
            "topic",
            b.to_str().expect("fixture path"),
        ],
    );
    fs::remove_file(b.join("old")).expect("deletion");
    git(&b, &["commit", "-am", "delete"]);
    fs::write(a.join("old"), "updated\n").expect("other change");
    git(&a, &["commit", "-am", "advance"]);
    let left = inspect(&a, Basis::Live("main"), None).await.expect("main");
    let right = inspect(&b, Basis::Live("main"), Some("old"))
        .await
        .expect("topic");
    assert_eq!(left.repository, right.repository);
    assert_ne!(left.worktree, right.worktree);
    assert_ne!(left.base, right.base);
    assert_eq!(right.base, base);
    assert_eq!(right.files["old"].edits[0].new_count, 0);
    assert!(right.selected.expect("deleted").current.is_none());
    fs::write(a.join("extra"), "other checkout").expect("unrelated");
    let closed = inspect(
        &a,
        Basis::Closed {
            base: &left.head,
            head: &right.head,
        },
        None,
    )
    .await
    .expect("immutable");
    assert_eq!(closed.base, base);
    assert_eq!(closed.files.len(), 1);
    assert!(closed.files.contains_key("old"));
}

#[tokio::test]
async fn semantic_read_is_only_for_a_changed_regular_file_in_the_registered_folder() {
    let owned = repo();
    let root = owned.path().join("main");
    fs::write(root.join("old"), "updated\n").expect("other change");
    symlink("../old", root.join("sub/link")).expect("link");
    for path in ["../old", "old", "sub/file", "sub/link", ".git/HEAD"] {
        let result = inspect(&root.join("sub"), Basis::Live("main"), Some(path)).await;
        assert!(
            result.is_err() || result.expect("result").selected.is_none(),
            "{path}"
        );
    }
}

#[test]
fn reports_need_both_coordinates_and_every_changed_byte() {
    let patch = "@@ -2 +2 @@\n-a\n+b\n";
    let context = "@@ -1,3 +1,3 @@ foo\n foo\n-a\n+b\n tail\n";
    assert_eq!(hunks(context), hunks(patch));
    assert_ne!(hunks(patch), hunks("@@ -2 +2 @@\n-a\n+B\n"));
    assert_ne!(hunks(patch), hunks("@@ -3 +3 @@\n-a\n+b\n"));
    assert_ne!(
        hunks(patch),
        hunks("@@ -2 +2 @@\n-a\n+b\n\\ No newline at end of file\n")
    );
    for incomplete in [
        "@@\n-a\n+b\n",
        "@@ -1,2 +1 @@\n-a\n+b\n",
        "@@ -2 +2 @@\n-a\n+b\nignored\n",
    ] {
        assert!(hunks(incomplete).is_none());
    }
}

#[tokio::test]
async fn git_index_reports_a_real_conflict_and_never_an_authored_hunk() {
    let owned = repo();
    let root = owned.path().join("main");
    let base = git(&root, &["rev-parse", "HEAD"]);
    git(&root, &["checkout", "-b", "other"]);
    fs::write(root.join("old"), "other\n").expect("theirs");
    git(&root, &["commit", "-am", "other"]);
    git(&root, &["checkout", "main"]);
    fs::write(root.join("old"), "ours\n").expect("ours");
    git(&root, &["commit", "-am", "main"]);
    git(&root, &["read-tree", "-m", &base, "main", "other"]);
    fs::write(root.join("sub/file"), "ordinary edit\n").expect("other file");
    let result = inspect(&root, Basis::Live("main"), Some("sub/file"))
        .await
        .expect("unmerged");
    let file = &result.files["old"];
    assert!(file.conflicted && file.edits.is_empty());
    assert_eq!(file.status, ChangeStatus::Unmerged);
    assert_eq!(result.files["sub/file"].edits.len(), 1);
    assert_eq!(
        result.selected.expect("other file").current.as_deref(),
        Some("ordinary edit\n")
    );
    fs::write(root.join("old"), "still resolving\n").expect("unresolved");
    let next = inspect(&root, Basis::Live("main"), None)
        .await
        .expect("next");
    assert_ne!(next.expect, result.expect);
    assert!(next.files["old"].conflicted && next.files["old"].edits.is_empty());
    assert!(
        inspect(&root, Basis::Live("main"), Some("old"))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_cancelled_staged_addition_does_not_hide_other_files_or_allow_a_read() {
    let owned = repo();
    let root = owned.path().join("main");
    fs::write(root.join("gone"), "stage only\n").expect("stage");
    git(&root, &["add", "gone"]);
    fs::remove_file(root.join("gone")).expect("delete");
    fs::write(root.join("old"), "real change\n").expect("real");
    let result = inspect(&root, Basis::Live("main"), Some("old"))
        .await
        .expect("other file");
    let absent = &result.files["gone"];
    assert!(absent.staged && absent.unstaged && absent.issue.is_some());
    assert!(absent.edits.is_empty());
    assert_eq!(result.files["old"].edits.len(), 1);
    assert_eq!(
        result.selected.expect("source").current.as_deref(),
        Some("real change\n")
    );
    assert!(
        inspect(&root, Basis::Live("main"), Some("gone"))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn submodule_files_are_not_traversed_or_reported_as_clean() {
    let owned = repo();
    let root = owned.path().join("main");
    let head = git(&root, &["rev-parse", "HEAD"]);
    git(
        &root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{head},child"),
        ],
    );
    assert!(matches!(
        inspect(&root, Basis::Live("main"), None).await,
        Err(Issue::Unsupported)
    ));
}

#[tokio::test]
async fn omitted_changes_never_look_like_an_empty_or_stable_list() {
    let owned = repo();
    let root = owned.path().join("main");
    fs::write(root.join("extra"), "one").expect("first");
    let changed = inspect_between(&root, Basis::Live("main"), None, || {
        fs::write(root.join("extra"), "two").expect("concurrent");
    })
    .await;
    assert!(matches!(changed, Err(Issue::Changed)));
    fs::write(root.join("extra"), [0, 1, 2]).expect("binary");
    let binary = inspect(&root, Basis::Live("main"), None)
        .await
        .expect("binary");
    assert_eq!(binary.files["extra"].issue, Some(Issue::Binary));
    for n in 0..MAX_FILES {
        fs::write(root.join(format!("f{n}")), []).expect("too many");
    }
    assert!(matches!(
        inspect(&root, Basis::Live("main"), None).await,
        Err(Issue::TooLarge)
    ));
}

#[tokio::test]
async fn no_checkout_filter_driver_or_hook_may_run_during_a_review() {
    let owned = repo();
    let root = owned.path().join("main");
    let index = fs::read(root.join(".git/index")).expect("index");
    let markers = devbox_test_support::Markers::new(owned.path());
    for key in [
        "filter.owned.clean",
        "filter.owned.process",
        "diff.external",
        "core.fsmonitor",
        "diff.owned.textconv",
    ] {
        let script = markers.script(key, "exit 1");
        git(&root, &["config", key, script.to_str().expect("owned")]);
    }
    fs::write(root.join(".gitattributes"), "* filter=owned diff=owned\n").expect("attributes");
    fs::write(root.join("old"), "edit\n").expect("change");
    let _review = inspect(&root, Basis::Live("main"), Some("old")).await;
    assert!(markers.fired().is_empty());
    assert_eq!(fs::read(root.join(".git/index")).expect("unchanged"), index);
}
