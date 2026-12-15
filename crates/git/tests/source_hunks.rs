mod source_support;
use devbox_git::hunks::{FileAction, change, snapshot};
use source_support::*;

#[tokio::test]
async fn stat_only_refresh_is_not_listed_as_a_content_change() {
    let r = repo();
    let dir = r.path();
    git(dir, &["config", "diff.autoRefreshIndex", "true"]);
    std::fs::File::open(dir.join("file.txt"))
        .expect("open owned file")
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000))
        .expect("change only the mtime");
    let changed = devbox_git::changed_files(dir, "HEAD")
        .await
        .expect("changed files");
    assert!(changed.is_empty(), "unexpected change {changed:?}");
}

#[tokio::test]
async fn full_hunk_stage_keeps_status_and_patch_reads_off_the_index_writer() {
    let r = repo();
    let dir = r.path();
    git(dir, &["config", "diff.autoRefreshIndex", "true"]);
    let path = dir.join("file.txt");
    let contents = std::fs::read_to_string(&path).expect("read original") + "staged hunk\n";
    std::fs::write(&path, &contents).expect("edit file");
    let preview = snapshot(dir, "file.txt", false)
        .await
        .expect("unstaged hunk");
    assert_eq!(preview.hunks.len(), 1);
    change(
        dir,
        "file.txt",
        Some(&preview.hunks[0].id),
        &preview.expect,
        FileAction::Stage,
    )
    .await
    .expect("stage all changes with git apply --cached");

    // git apply --cached leaves the blob up to date but its stat cache cold.
    // Polls that refresh it write index.lock and can race a real commit.
    let index = || std::fs::read(dir.join(".git/index")).expect("read owned index");
    let staged = index();
    let status = devbox_git::source_queries::status(dir)
        .await
        .expect("read source status");
    assert!(staged == index(), "reading status rewrote the index");
    assert!(
        snapshot(dir, "file.txt", false)
            .await
            .expect("read empty patch")
            .patch
            .is_empty()
    );
    assert!(staged == index(), "reading a patch rewrote the index");
    devbox_git::branches::commit(dir, "owned hunk", false, &status.expect)
        .await
        .expect("commit staged hunk");
    assert_eq!(git(dir, &["show", "HEAD:file.txt"]), contents);
    assert_eq!(
        git(dir, &["config", "diff.autoRefreshIndex"]).trim(),
        "true"
    );
}

#[tokio::test]
async fn stage_and_unstage_a_single_hunk() {
    let r = repo();
    let d = r.path();
    edit(d);
    let s = snapshot(d, "file.txt", false)
        .await
        .expect("capture owned source snapshot");
    assert_eq!(s.hunks.len(), 2);
    change(
        d,
        "file.txt",
        Some(&s.hunks[0].id),
        &s.expect,
        FileAction::Stage,
    )
    .await
    .expect("owned source result");
    let index = git(d, &["show", ":file.txt"]);
    assert!(index.contains("first change"));
    assert!(!index.contains("second change"));
    let s = snapshot(d, "file.txt", true)
        .await
        .expect("capture owned source snapshot");
    change(
        d,
        "file.txt",
        Some(&s.hunks[0].id),
        &s.expect,
        FileAction::Unstage,
    )
    .await
    .expect("owned source result");
    assert!(git(d, &["diff", "--cached"]).is_empty());
    assert!(git(d, &["diff"]).contains("second change"));
}
#[tokio::test]
async fn discard_hunk_restores_only_that_hunk() {
    let r = repo();
    let d = r.path();
    edit(d);
    let s = snapshot(d, "file.txt", false)
        .await
        .expect("capture owned source snapshot");
    change(
        d,
        "file.txt",
        Some(&s.hunks[0].id),
        &s.expect,
        FileAction::Discard,
    )
    .await
    .expect("owned source result");
    let disk = std::fs::read_to_string(d.join("file.txt")).expect("read owned fixture text");
    assert!(!disk.contains("first change"));
    assert!(disk.contains("second change"));
    assert!(git(d, &["diff", "--cached"]).is_empty());
}
#[tokio::test]
async fn stale_hunk_or_file_snapshot_changes_nothing() {
    let r = repo();
    let d = r.path();
    edit(d);
    let s = snapshot(d, "file.txt", false)
        .await
        .expect("capture owned source snapshot");
    std::fs::write(d.join("file.txt"), "later external content\n").expect("write owned fixture");
    let before = git(d, &["diff"]);
    assert!(
        change(
            d,
            "file.txt",
            Some(&s.hunks[0].id),
            &s.expect,
            FileAction::Discard
        )
        .await
        .is_err()
    );
    assert_eq!(git(d, &["diff"]), before);
    assert!(git(d, &["diff", "--cached"]).is_empty());
}
#[tokio::test]
async fn unstage_rename_restores_both_index_endpoints_and_preserves_unrelated() {
    let r = repo();
    let d = r.path();
    git(d, &["mv", "file.txt", "renamed"]);
    std::fs::write(d.join("unrelated"), "unrelated").expect("write owned fixture");
    git(d, &["add", "unrelated"]);
    let s = snapshot(d, "renamed", true)
        .await
        .expect("capture owned source snapshot");
    change(d, "renamed", None, &s.expect, FileAction::Unstage)
        .await
        .expect("owned source result");
    let names = git(d, &["diff", "--cached", "--name-only"]);
    assert_eq!(names.trim(), "unrelated");
    assert!(d.join("renamed").exists());
    assert!(!d.join("file.txt").exists());
}
