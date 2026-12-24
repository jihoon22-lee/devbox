//! What the view of an untrusted folder answers: only what is inside it, with paths and states
//! relative to it.
#![cfg(target_os = "linux")]

mod untrusted_support;

use devbox_git::{
    GitError,
    untrusted::{MAX_NAME_BYTES, UntrustedError, UntrustedPatch, UntrustedStatus},
};
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    os::unix::{ffi::OsStrExt, fs::symlink},
};
use untrusted_support::*;

use UntrustedStatus::{Added, Conflicted, Deleted, Modified, Untracked};

const STATUS: &[&str] = &["status"];

#[tokio::test]
async fn nothing_outside_the_folder_is_shown() {
    let Some(lab) = isolated("nothing_outside_the_folder_is_shown", |_| Vec::new()) else {
        return;
    };
    let outside = lab.root.join("outside");
    write(&outside.join("secret.txt"), &format!("{SECRET}\n"));
    write(&outside.join("dir/f.txt"), &format!("{SECRET}\n"));
    let repo = lab.repo(
        "links",
        &[
            ("plain.txt", "inside\n"),
            ("dir/f.txt", "inside\n"),
            ("keep.txt", "k\n"),
        ],
        "",
    );
    std::fs::remove_file(repo.join("plain.txt")).expect("owned file");
    symlink(outside.join("secret.txt"), repo.join("plain.txt")).expect("link");
    std::fs::remove_dir_all(repo.join("dir")).expect("owned folder");
    symlink(outside.join("dir"), repo.join("dir")).expect("link");
    symlink(outside.join("secret.txt"), repo.join("new-link")).expect("link");
    let view = quiet_view(&lab, &repo).await;
    let folder = open(&repo).await.expect("work tree");
    let mut shown: Vec<UntrustedPatch> = view.patches.into_values().collect();
    for path in ["plain.txt", "dir/f.txt", "dir", "new-link"] {
        shown.push(folder.patch(path).await.expect("patch"));
    }
    assert!(!format!("{shown:?}").contains(SECRET));
    for path in [
        "",
        ".",
        "..",
        "../outside/secret.txt",
        "a//b",
        "a/",
        "/etc/passwd",
        "a/./b",
    ] {
        assert!(
            matches!(
                folder.patch(path).await,
                Err(UntrustedError::Git(GitError::InvalidInput))
            ),
            "{path:?}"
        );
    }

    // A crafted index names a file above the folder. Git does not check the trailing checksum.
    let repo = lab.repo(
        "crafted",
        &[("aa/outside/secret.txt", "inside\n"), ("k", "k\n")],
        "",
    );
    let index = std::fs::read(repo.join(".git/index")).expect("index");
    let (from, to) = (b"aa/outside/secret.txt", b"../outside/secret.txt");
    let at = index
        .windows(from.len())
        .position(|w| w == from)
        .expect("entry");
    let mut crafted = index;
    crafted[at..at + to.len()].copy_from_slice(to);
    std::fs::write(repo.join(".git/index"), crafted).expect("crafted index");
    let listed = lab.git(&repo, &["ls-files"]);
    assert!(listed.contains("../outside/secret.txt"), "{listed}");
    lab.markers.fired();
    let before = snapshot(&repo.join(".git"));
    let folder = open(&repo).await.expect("work tree");
    let changes = folder.changes(5000).await.expect("changes");
    assert!(changes.items.iter().all(|c| !c.path.contains("..")));
    assert!(changes.truncated);
    let files = folder.files(20_000).await.expect("files");
    assert!(files.paths.iter().all(|p| !p.contains("..")));
    assert!(files.truncated);
    for change in &changes.items {
        // Git itself gives up on some of this index; either way nothing outside is shown.
        let patch = folder.patch(&change.path).await;
        assert!(!format!("{patch:?}").contains(SECRET));
    }
    assert_eq!(lab.markers.fired(), Vec::<String>::new());
    assert_eq!(snapshot(&repo.join(".git")), before);

    // A name below a listed one that leads out again: Git would answer for it with `note`.
    let repo = lab.repo("below", &[("note", "one\n")], "");
    std::fs::remove_file(repo.join("note")).expect("owned file");
    write(&repo.join("note/aa/bb/outside/secret.txt"), "placeholder\n");
    lab.git(&repo, &["add", "-A"]);
    std::fs::remove_dir_all(repo.join("note/aa")).expect("owned folder");
    let index = std::fs::read(repo.join(".git/index")).expect("index");
    let (from, to) = (
        b"note/aa/bb/outside/secret.txt",
        b"note/../../outside/secret.txt",
    );
    let at = index
        .windows(from.len())
        .position(|w| w == from)
        .expect("entry");
    let mut crafted = index;
    crafted[at..at + to.len()].copy_from_slice(to);
    std::fs::write(repo.join(".git/index"), crafted).expect("crafted index");
    let folder = open(&repo).await.expect("work tree");
    let patch = folder.patch("note").await;
    assert!(!format!("{patch:?}").contains(SECRET), "{patch:?}");
    assert!(patch.is_err(), "{patch:?}");

    let victim = lab.repo("victim", &[("v.txt", "one\n")], "");
    append(&victim.join("v.txt"), format!("{SECRET}\n").as_bytes());
    let repo = lab.repo("elsewhere", &[("v.txt", "one\n")], "");
    lab.git(
        &repo,
        &["config", "core.worktree", victim.to_str().expect("path")],
    );
    assert!(lab.git(&repo, &["status", "--porcelain"]).contains("v.txt"));
    assert!(
        open(&repo).await.is_none(),
        "core.worktree points elsewhere"
    );

    let bare = lab.root.join("bare.git");
    lab.git(
        &lab.root,
        &["init", "-q", "--bare", bare.to_str().expect("path")],
    );
    assert!(open(&bare).await.is_none(), "bare");
    assert!(open(&victim.join(".git")).await.is_none(), "inside .git");
    assert!(open(&outside).await.is_none(), "not a repository");
    // What a removed or pruned worktree leaves, also one that was made on Windows.
    for (name, gitdir) in [
        ("leftover", "/nowhere/.git/worktrees/x"),
        ("windows", "C:/repo/.git/worktrees/x"),
    ] {
        let dir = lab.root.join(name);
        write(&dir.join(".git"), &format!("gitdir: {gitdir}\n"));
        assert!(open(&dir).await.is_none(), "{name}");
    }
}

#[tokio::test]
async fn paths_and_states() {
    let Some(lab) = isolated("paths_and_states", |_| Vec::new()) else {
        return;
    };
    let repo = lab.repo(
        "below",
        &[
            ("top.txt", "t\n"),
            ("in/ner/x.txt", "one\n"),
            ("in/ner/gone.txt", "g\n"),
            ("in/ner/kept.txt", "k\n"),
        ],
        "",
    );
    for (key, value) in [
        ("diff.noprefix", "true"),
        ("diff.mnemonicPrefix", "true"),
        ("color.diff", "always"),
        ("diff.relative", "false"),
        ("status.relativePaths", "false"),
        ("status.showStash", "true"),
        ("diff.renames", "copies"),
    ] {
        lab.git(&repo, &["config", key, value]);
    }
    append(&repo.join("top.txt"), b"stashed\n");
    lab.git(&repo, &["stash", "-q"]);
    append(&repo.join("top.txt"), b"changed\n");
    append(&repo.join("in/ner/x.txt"), b"changed\n");
    std::fs::remove_file(repo.join("in/ner/gone.txt")).expect("owned file");
    lab.git(&repo, &["rm", "-q", "--cached", "in/ner/kept.txt"]);
    write(&repo.join("in/ner/한글 새.txt"), "n\n");
    write(&repo.join("in/ner/added.txt"), "a\n");
    lab.git(&repo, &["add", "in/ner/added.txt"]);
    lab.git(&repo, &["init", "-q", "in/ner/child"]);
    write(&repo.join("in/ner/child/c.txt"), "c\n");
    let sub = repo.join("in/ner");
    let view = quiet_view(&lab, &sub).await;
    assert_eq!(
        view.states(),
        [
            ("added.txt", Added),
            ("child", Untracked),
            ("gone.txt", Deleted),
            ("kept.txt", Untracked),
            ("x.txt", Modified),
            ("한글 새.txt", Untracked),
        ]
        .into()
    );
    for change in &view.changes.items {
        assert_eq!(change.repository, change.path == "child", "{}", change.path);
        assert!(!change.filtered);
    }
    assert!(!view.changes.truncated);
    assert!(
        view.text("x.txt")
            .starts_with("diff --git a/x.txt b/x.txt\n")
    );
    assert!(!view.text("x.txt").contains('\u{1b}'));
    assert_eq!(view.text("한글 새.txt"), "");
    // `gone.txt` is still tracked, `kept.txt` is a new file again, `child` is not a file.
    let names = ["added.txt", "gone.txt", "kept.txt", "x.txt", "한글 새.txt"];
    let files: BTreeSet<_> = view.files.paths.iter().map(String::as_str).collect();
    assert_eq!(files, names.into());
    assert!(!view.files.truncated);

    let folder = open(&sub).await.expect("work tree");
    let few = folder.changes(2).await.expect("changes");
    assert_eq!((few.items.len(), few.truncated), (2, true));
    let few = folder.files(2).await.expect("files");
    assert_eq!((few.paths.len(), few.truncated), (2, true));

    // The patch is cut at a character boundary at 1 MiB.
    write(&sub.join("x.txt"), &"가\n".repeat(400_000));
    let UntrustedPatch::Text { patch, truncated } = folder.patch("x.txt").await.expect("patch")
    else {
        panic!("missing")
    };
    assert!(truncated && patch.len() <= 1024 * 1024 && patch.len() > 1024 * 1024 - 4);

    // A name that is not UTF-8 is left out and said so.
    std::fs::write(sub.join(OsStr::from_bytes(b"bad\xff")), "x").expect("owned file");
    let changes = folder.changes(5000).await.expect("changes");
    assert!(changes.truncated);
    assert!(changes.items.iter().all(|c| !c.path.starts_with("bad")));
    assert!(folder.files(20_000).await.expect("files").truncated);

    for format in ["sha1", "sha256"] {
        let repo = lab.root.join(format!("unborn-{format}"));
        std::fs::create_dir(&repo).expect("owned repo");
        lab.git(&repo, &["init", "-q", &format!("--object-format={format}")]);
        write(&repo.join("a.txt"), "one\n");
        lab.git(&repo, &["add", "a.txt"]);
        write(&repo.join("b.txt"), "b\n");
        let view = quiet_view(&lab, &repo).await;
        assert_eq!(
            view.states(),
            [("a.txt", Added), ("b.txt", Untracked)].into()
        );
        assert!(view.text("a.txt").contains("+one"), "{format}");
    }

    let repo = lab.repo("conflict", &[("a.txt", "one\n")], "");
    lab.git(&repo, &["checkout", "-qb", "other"]);
    write(&repo.join("a.txt"), "theirs\n");
    lab.git(&repo, &["commit", "-qam", "theirs"]);
    lab.git(&repo, &["checkout", "-q", "main"]);
    write(&repo.join("a.txt"), "ours\n");
    lab.git(&repo, &["commit", "-qam", "ours"]);
    assert!(
        !lab.run(&repo, &["merge", "-q", "other"], &[])
            .status
            .success()
    );
    let view = quiet_view(&lab, &repo).await;
    assert_eq!(view.states(), [("a.txt", Conflicted)].into());
    assert!(view.text("a.txt").contains("<<<<<<<"));
    assert_eq!(view.files.paths, ["a.txt"]);
}

#[tokio::test]
async fn a_filtered_file_is_marked() {
    let Some(lab) = isolated("a_filtered_file_is_marked", |_| Vec::new()) else {
        return;
    };
    let clean = lab.script("upper", "tr a-z A-Z");
    write(
        &lab.home.join(".gitconfig"),
        &format!("[filter \"up\"]\n\tclean = {clean}\n\tsmudge = tr A-Z a-z\n\trequired = true\n"),
    );
    let repo = lab.repo(
        "lfs-like",
        &[
            ("big.up", "hello\n"),
            ("plain.txt", "one\n"),
            ("other.x", "one\n"),
        ],
        "*.up filter=up\n*.x filter=unconfigured\n",
    );
    touch(&repo.join("big.up"));
    append(&repo.join("plain.txt"), b"changed\n");
    append(&repo.join("other.x"), b"changed\n");
    lab.assert_hostile(&repo, &[STATUS], &["upper"]);
    let view = quiet_view(&lab, &repo).await;
    let marks: Vec<_> = view
        .changes
        .items
        .iter()
        .map(|c| (c.path.as_str(), c.filtered))
        .collect();
    assert_eq!(
        marks,
        [("big.up", true), ("other.x", false), ("plain.txt", false)]
    );
}

/// An index can name far more than it weighs, so the file list has limits in bytes too.
#[tokio::test]
async fn the_file_list_is_limited_in_bytes() {
    let Some(lab) = isolated("the_file_list_is_limited_in_bytes", |_| Vec::new()) else {
        return;
    };
    let repo = lab.repo(
        "names",
        &[("aaaa", "1\n"), ("bbbb", "2\n"), ("cccc", "3\n")],
        "",
    );
    let folder = open(&repo).await.expect("work tree");
    let cut = folder.files_within(20_000, 8).await.expect("files");
    assert_eq!(cut.paths, ["aaaa", "bbbb"]);
    assert!(cut.truncated);
    let whole = folder.files_within(20_000, 12).await.expect("files");
    assert_eq!(whole.paths.len(), 3);
    assert!(!whole.truncated);

    let blob = lab.git(&repo, &["hash-object", "-w", "aaaa"]);
    for name in ["x".repeat(MAX_NAME_BYTES - 1), "0".repeat(MAX_NAME_BYTES)] {
        let entry = format!("100644,{blob},{name}");
        lab.git(&repo, &["update-index", "--add", "--cacheinfo", &entry]);
    }
    let folder = open(&repo).await.expect("work tree");
    let files = folder.files(20_000).await.expect("files");
    let lengths: Vec<_> = files.paths.iter().map(String::len).collect();
    assert_eq!(lengths, [4, 4, 4, MAX_NAME_BYTES - 1]);
    assert!(files.truncated);
    // The list of changes has the same limit for one name.
    let changes = folder.changes(5000).await.expect("changes");
    let lengths: Vec<_> = changes.items.iter().map(|c| c.path.len()).collect();
    assert_eq!(lengths, [MAX_NAME_BYTES - 1]);
    assert!(changes.truncated);
    // A name that is left out counts toward the number of files.
    let counted = folder.files(4).await.expect("files");
    assert_eq!(counted.paths.len(), 3, "{:?}", counted.paths);
    assert!(counted.truncated);
}

#[tokio::test]
async fn the_list_of_changes_is_limited_in_bytes() {
    let Some(lab) = isolated("the_list_of_changes_is_limited_in_bytes", |_| Vec::new()) else {
        return;
    };
    let repo = lab.repo("changed", &[("aaaa", "1\n"), ("bbbb", "2\n")], "");
    for name in ["aaaa", "bbbb", "cccc"] {
        write(&repo.join(name), "changed\n");
    }
    let folder = open(&repo).await.expect("work tree");
    let cut = folder.changes_within(5000, 8).await.expect("changes");
    assert_eq!(cut.items.len(), 2);
    assert!(cut.truncated);
    let whole = folder.changes_within(5000, 12).await.expect("changes");
    assert_eq!(whole.items.len(), 3);
    assert!(!whole.truncated);
}
