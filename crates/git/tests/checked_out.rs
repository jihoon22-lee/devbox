//! What a new checkout of a commit would hold.
#![cfg(target_os = "linux")]

mod source_support;

use devbox_git::{
    GitError,
    checked_out::{CheckedOut, checked_out},
};
use source_support::{git, repo};
use std::path::Path;

const FILES: usize = 100;
const BYTES: usize = 1024 * 1024;

fn write(root: &Path, path: &str, text: &[u8]) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("folder")).expect("folder");
    std::fs::write(file, text).expect("write owned fixture");
}

fn commit(root: &Path) {
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "next"]);
}

/// Commits an entry that is no regular file, also where the file system has no such thing.
fn commit_entry(root: &Path, mode: &str, path: &str) {
    let id = if mode == "160000" {
        git(root, &["rev-parse", "HEAD"])
    } else {
        write(root, "target", b"../elsewhere");
        git(root, &["hash-object", "-w", "target"])
    };
    let entry = format!("{mode},{},{path}", id.trim());
    git(root, &["update-index", "--add", "--cacheinfo", &entry]);
    git(root, &["commit", "-qm", "entry"]);
}

async fn read(root: &Path, path: &str) -> Result<Vec<CheckedOut>, GitError> {
    checked_out(root, "main", path, FILES, BYTES, BYTES).await
}

fn file(path: &str, bytes: &[u8]) -> CheckedOut {
    CheckedOut {
        path: path.into(),
        bytes: bytes.into(),
    }
}

#[tokio::test]
async fn a_name_is_a_file_or_all_of_a_folder() {
    let repo = repo();
    let root = repo.path();
    write(root, "a/one.json", b"{}\n");
    // Neither the end of a file nor a line of it is taken for the end of what was read.
    write(root, "a/b/two 한.bin", b"\n\0\n\nblob 3\nno end");
    write(root, "a/empty", b"");
    write(root, "ab", b"beside");
    commit(root);
    assert_eq!(
        read(root, "a").await,
        Ok(vec![
            file("a/b/two 한.bin", b"\n\0\n\nblob 3\nno end"),
            file("a/empty", b""),
            file("a/one.json", b"{}\n"),
        ])
    );
    assert_eq!(read(root, "ab").await, Ok(vec![file("ab", b"beside")]));
    for nothing in ["b", "a/three", "ab/below", "c/d/e"] {
        assert_eq!(read(root, nothing).await, Ok(Vec::new()), "{nothing}");
    }
}

#[tokio::test]
async fn the_commit_is_read_and_not_the_folder() {
    let repo = repo();
    let root = repo.path();
    write(root, ".gitattributes", b"*.txt text eol=crlf\n");
    write(root, "deep/note.txt", b"one\ntwo\n");
    commit(root);
    let committed = || Ok(vec![file("deep/note.txt", b"one\r\ntwo\r\n")]);
    assert_eq!(read(root, "deep/note.txt").await, committed());
    // What is only in the folder, with other attributes.
    write(root, ".gitattributes", b"*.txt -text\n");
    write(root, "deep/note.txt", b"three\n");
    write(root, "deep/new.txt", b"new\n");
    git(root, &["add", "-A"]);
    assert_eq!(read(root, "deep").await, committed());
    // A name counts from the top, also from a folder below it.
    assert_eq!(read(&root.join("deep"), "deep").await, committed());
    assert_eq!(read(&root.join("deep"), "note.txt").await, Ok(Vec::new()));
}

#[tokio::test]
async fn what_leads_elsewhere_is_not_read() {
    for mode in ["120000", "160000"] {
        let repo = repo();
        let root = repo.path();
        write(root, "a/plain", b"plain");
        commit(root);
        commit_entry(root, mode, "a/b/entry");
        for path in ["a/b/entry", "a", "a/b/entry/below", "a/b/entry/far/below"] {
            let read = read(root, path).await;
            assert_eq!(read, Err(GitError::InvalidOutput), "{mode} {path}");
        }
        // One that is beside the way is in nobody's way.
        assert_eq!(
            read(root, "a/plain").await,
            Ok(vec![file("a/plain", b"plain")])
        );
        assert_eq!(read(root, "a/b/other/below").await, Ok(Vec::new()));
    }
}

#[tokio::test]
async fn more_than_the_limits_is_not_read() {
    let repo = repo();
    let root = repo.path();
    write(root, "a/one", b"12345");
    write(root, "a/two", b"67890");
    commit(root);
    let limited = async |files, bytes| {
        let read = checked_out(root, "main", "a", files, bytes, BYTES).await;
        read.map(|files| files.len())
    };
    assert_eq!(limited(2, 10).await, Ok(2));
    assert_eq!(limited(1, 10).await, Err(GitError::LimitExceeded));
    assert_eq!(limited(2, 9).await, Err(GitError::LimitExceeded));
    assert_eq!(
        checked_out(root, "main", "a", 2, 10, 4).await,
        Err(GitError::LimitExceeded)
    );
}

#[tokio::test]
async fn only_a_commit_and_a_name_are_looked_up() {
    let repo = repo();
    let root = repo.path();
    assert!(
        checked_out(root, "gone", "file.txt", FILES, BYTES, BYTES)
            .await
            .is_err()
    );
    for path in ["", "a\nb", "a\0b"] {
        assert_eq!(
            read(root, path).await,
            Err(GitError::InvalidInput),
            "{path:?}"
        );
    }
    // Not a pattern.
    assert_eq!(read(root, "*.txt").await, Ok(Vec::new()));
}

#[tokio::test]
async fn checking_a_commit_never_starts_an_external_filter() {
    let repo = repo();
    let root = repo.path();
    write(root, ".gitattributes", b"deep/note.txt filter=owned\n");
    write(root, "deep/note.txt", b"plain\n");
    commit(root);
    git(
        root,
        &["config", "filter.owned.smudge", "touch filter-ran && cat"],
    );
    // The project and index need not select the same filter as the branch.
    write(root, ".gitattributes", b"deep/note.txt -filter\n");
    git(root, &["add", ".gitattributes"]);
    for dir in [root, &root.join("deep")] {
        let result = read(dir, "deep/note.txt").await;
        assert!(!root.join("filter-ran").exists());
        assert!(result.is_err());
    }
    assert!(read(root, "file.txt").await.is_ok());
    git(root, &["config", "--unset", "filter.owned.smudge"]);
    git(
        root,
        &["config", "filter.owned.process", "touch filter-ran"],
    );
    assert!(read(root, "deep").await.is_err());
    assert!(!root.join("filter-ran").exists());
}

mod untrusted_support;

#[tokio::test]
async fn checkout_ignores_inherited_git_config() {
    let env = |root: &Path| vec![("GIT_CONFIG", root.join("empty.cfg").into_os_string())];
    let Some(lab) = untrusted_support::isolated("checkout_ignores_inherited_git_config", env)
    else {
        return;
    };
    untrusted_support::write(&lab.root.join("empty.cfg"), "");
    let repo = lab.repo(
        "settings",
        &[("tool.json", untrusted_support::SECRET)],
        "*.json filter=local\n",
    );
    let script = lab.script("smudge", "cat");
    lab.git(&repo, &["config", "filter.local.smudge", &script]);
    lab.assert_hostile(
        &repo,
        &[&["cat-file", "--filters", "HEAD:tool.json"]],
        &["smudge"],
    );
    let result = read(&repo, "tool.json").await;
    assert_eq!(lab.markers.fired(), Vec::<String>::new());
    assert!(result.is_err());
}

#[tokio::test]
async fn checkout_never_fetches_a_promised_blob() {
    let Some(lab) =
        untrusted_support::isolated("checkout_never_fetches_a_promised_blob", |_| vec![])
    else {
        return;
    };
    let source = lab.repo("source", &[("settings", "{}")], "");
    lab.git(&source, &["config", "uploadpack.allowFilter", "true"]);
    lab.git(
        &source,
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    );
    let url = format!("file://{}", source.display());
    lab.git(
        &lab.root,
        &[
            "clone",
            "-q",
            "--filter=blob:none",
            "--no-checkout",
            &url,
            "partial",
        ],
    );
    let repo = lab.root.join("partial");
    let fetch = lab.script("lazy-fetch", "exit 1");
    lab.git(&repo, &["config", "remote.origin.uploadpack", &fetch]);
    lab.assert_hostile(
        &repo,
        &[&["cat-file", "--filters", "HEAD:settings"]],
        &["lazy-fetch"],
    );
    let result = read(&repo, "settings").await;
    assert_eq!(lab.markers.fired(), Vec::<String>::new());
    assert!(result.is_err());
}

#[tokio::test]
async fn checkout_checks_old_git_before_resolving_a_commit() {
    let env = |root: &Path| {
        let mut path = devbox_test_support::old_git(root).into_os_string();
        path.push(":");
        path.push(std::env::var_os("PATH").expect("PATH"));
        vec![("PATH", path)]
    };
    let Some(lab) =
        untrusted_support::isolated("checkout_checks_old_git_before_resolving_a_commit", env)
    else {
        return;
    };
    let source = lab.repo("source", &[("a", "text")], "");
    let repo = lab.repo("partial", &[("settings", "{}")], "");
    let fetch = lab.script("old-fetch", "exit 1");
    lab.git(
        &repo,
        &[
            "config",
            "remote.origin.url",
            &format!("file://{}", source.display()),
        ],
    );
    lab.git(&repo, &["config", "remote.origin.promisor", "true"]);
    lab.git(&repo, &["config", "remote.origin.uploadpack", &fetch]);
    untrusted_support::write(
        &repo.join(".git/refs/heads/main"),
        &format!("{}\n", "1".repeat(40)),
    );
    lab.assert_hostile(
        &repo,
        &[&["rev-parse", "--verify", "main^{commit}"]],
        &["old-fetch"],
    );
    let result = read(&repo, "settings").await;
    assert_eq!(lab.markers.fired(), Vec::<String>::new());
    assert!(result.is_err());
}
