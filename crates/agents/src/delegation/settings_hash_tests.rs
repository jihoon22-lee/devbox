use super::settings_hash::{of_folder, of_worktree, still};
use super::store::SeenFile;
use std::{fs, os::unix::fs::symlink};

fn file(name: &str, branch: bool, hash: &str) -> SeenFile {
    SeenFile {
        name: name.into(),
        branch,
        hash: hash.into(),
    }
}

#[test]
fn the_worktree_has_what_was_confirmed() {
    let seen = [
        file("local", false, "a"),
        file("both", false, "b"),
        file("both", true, "c"),
    ];
    let work = file("both", true, "c");
    assert_eq!(still(&seen, &[seen[0].clone(), work.clone()]), Ok(()));
    assert_eq!(still(&seen, std::slice::from_ref(&work)), Ok(()));
    assert_eq!(
        still(&seen, &[file("both", false, "d")]),
        Err("both".into())
    );
    assert_eq!(
        still(&seen, &[work, file("new", false, "b")]),
        Err("new".into())
    );
    assert_eq!(still(&seen, &seen[..2]), Err("both".into()));
    assert_eq!(still(&seen, &[]), Err("both".into()));
}

#[test]
fn the_contents_of_a_directory_are_ordered_and_links_are_text() {
    let owned = tempfile::tempdir().expect("folder");
    let dir = owned.path().join("d");
    fs::create_dir(&dir).expect("d");
    let outside = owned.path().join("outside");
    let link = dir.join("a");
    symlink(&outside, &link).expect("link");
    fs::write(dir.join("z"), "test").expect("z");
    let read = || of_folder(&[("d".into(), dir.clone())]).expect("read");
    let first = read();
    fs::write(&outside, "changed").expect("outside");
    assert_eq!(first, read());
    fs::remove_file(&link).expect("unlink");
    symlink("elsewhere", &link).expect("different link");
    assert_ne!(first, read());
    let second = read();
    fs::rename(dir.join("z"), dir.join("y")).expect("rename");
    assert_ne!(second, read());
}

#[test]
fn limits_are_inclusive_and_unreadable_is_never_empty() {
    let owned = tempfile::tempdir().expect("folder");
    let dir = owned.path();
    let path = dir.join("file");
    let named = ("file".to_owned(), path.clone());
    let read = || of_folder(std::slice::from_ref(&named));
    assert!(read().is_none());
    fs::write(&path, b"").expect("empty");
    assert_eq!(
        read().expect("hash")[0].hash,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert!(of_folder(&vec![named.clone(); 200]).is_some());
    assert!(of_folder(&vec![named.clone(); 201]).is_none());
    let large = fs::File::create(&path).expect("file");
    large.set_len(1024 * 1024 + 1).expect("too big");
    assert!(read().is_none());
    large.set_len(1024 * 1024).expect("at limit");
    assert!(read().is_some());
    let all = || of_folder(&[("d".into(), dir.to_owned())]);
    for n in 1..16 {
        fs::hard_link(&path, dir.join(n.to_string())).expect("another entry");
    }
    assert!(all().is_some());
    fs::write(dir.join("one"), b"1").expect("one more byte");
    assert!(all().is_none());
    large.set_len(0).expect("empty");
    for n in 17..2000 {
        fs::hard_link(&path, dir.join(n.to_string())).expect("empty file");
    }
    assert!(all().is_some());
    fs::write(dir.join("last"), b"").expect("one too many");
    assert!(all().is_none());
}

#[test]
fn changing_an_entry_to_a_link_changes_the_directory_hash() {
    let root = tempfile::tempdir().expect("root");
    let dir = root.path().join("extensions");
    fs::create_dir(&dir).expect("directory");
    fs::write(root.path().join("other"), "different").expect("target");
    let path = dir.join("file");
    fs::write(&path, "../other").expect("regular file");
    let read = || of_folder(&[("extensions".into(), dir.clone())]).expect("digest");
    let regular = read();
    fs::remove_file(&path).expect("remove");
    symlink("../other", &path).expect("link");
    assert_ne!(regular, read());
}

#[test]
fn the_project_copy_cannot_replace_a_missing_worktree_file() {
    use devbox_harness::adapter::{Family, Place, tool};
    let root = tempfile::tempdir().expect("root");
    let project = root.path().join("project");
    let work = root.path().join("work");
    let git = project.join(".git");
    let linked = git.join("worktrees/work");
    fs::create_dir_all(&linked).expect("metadata");
    fs::write(git.join("HEAD"), "ref: refs/heads/main\n").expect("main head");
    fs::write(linked.join("HEAD"), "ref: refs/heads/work\n").expect("linked head");
    for dir in [&project, &work] {
        fs::create_dir_all(dir.join(".codex")).expect("settings");
        fs::write(dir.join(".codex/config.toml"), "same").expect("config");
    }
    fs::write(work.join(".codex/hooks.json"), "{}").expect("hooks");
    fs::write(work.join(".git"), format!("gitdir: {}\n", linked.display())).expect("link");
    fs::write(linked.join("commondir"), "../..\n").expect("common");
    fs::write(
        linked.join("gitdir"),
        format!("{}\n", work.join(".git").display()),
    )
    .expect("gitdir");
    let read = || {
        let found = tool(Family::Codex)
            .trust_files(&Place {
                folder: &work,
                home: root.path(),
                var: &|_| None,
                command: "codex",
            })
            .expect("shown");
        of_worktree(&work, &project, &found.files).expect("read")
    };
    let seen = read();
    assert_eq!(seen.len(), 3);
    assert_eq!(seen.iter().filter(|file| file.branch).count(), 2);
    assert_eq!(still(&seen, &read()), Ok(()));
    fs::remove_file(work.join(".codex/config.toml")).expect("remove only the worktree copy");
    assert_eq!(read().len(), 2);
    assert_eq!(still(&seen, &read()), Err(".codex/config.toml".into()));
}
