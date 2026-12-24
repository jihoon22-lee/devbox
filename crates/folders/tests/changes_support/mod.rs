//! Fixtures shared by the tests of finding and changes.
// Each test binary uses its own part of these.
#![allow(dead_code)]

use devbox_folders::*;
use devbox_protocol::Fail;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

/// An owned temporary folder, its links resolved.
pub struct Fixture {
    _dir: tempfile::TempDir,
    pub root: PathBuf,
}

pub fn fixture_in(parent: &Path) -> Fixture {
    let dir = tempfile::tempdir_in(parent).expect("fixture");
    let root = dir.path().canonicalize().expect("fixture");
    Fixture { _dir: dir, root }
}

pub fn fixture() -> Fixture {
    fixture_in(&std::env::temp_dir())
}

pub fn write(root: &Path, relative: &str, bytes: &[u8]) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("fixture folder");
    std::fs::write(path, bytes).expect("fixture file");
}

/// Setup Git that takes nothing from the user's settings or environment.
pub fn git(dir: &Path, args: &[&str]) -> String {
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
pub fn repository(root: &Path, files: &[&str]) {
    git(root, &["init", "-q", "-b", "main"]);
    for file in files {
        write(root, file, b"one\n");
    }
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "--allow-empty", "-m", "first"]);
}

pub async fn open(s: &FoldersService, path: &Path) -> String {
    s.open(path.to_path_buf()).await.expect("open").id
}

pub async fn find(s: &Arc<FoldersService>, view: &str, query: &str) -> FolderHits {
    let query = FolderFind {
        view: view.into(),
        query: query.into(),
        limit: 200,
    };
    s.find(query).await.expect("find")
}

pub fn paths(hits: &FolderHits) -> Vec<&str> {
    hits.items.iter().map(|hit| hit.path.as_str()).collect()
}

pub async fn changes(s: &FoldersService, view: &str) -> Result<FolderChanges> {
    s.changes(FolderViewRef { view: view.into() }).await
}

pub async fn changed(s: &FoldersService, view: &str) -> Vec<(String, FolderChangeStatus)> {
    let listed = changes(s, view).await.expect("changes");
    listed
        .items
        .into_iter()
        .map(|c| (c.path, c.status))
        .collect()
}

pub fn file(view: &str, path: &str) -> FolderFileQuery {
    FolderFileQuery {
        view: view.into(),
        path: path.into(),
    }
}

pub async fn patch(s: &FoldersService, view: &str, path: &str) -> Result<FolderPatch> {
    s.patch(file(view, path)).await
}

pub fn refusal<T>(result: Result<T>) -> FoldersError {
    match result {
        Err(Fail::Domain(error)) => error,
        Err(Fail::Internal(message)) => panic!("internal: {message}"),
        Ok(_) => panic!("was not refused"),
    }
}
