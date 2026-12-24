//! What find, changes and patches never show: private folders and files, by any way to them,
//! and anything outside the viewed folder.
mod changes_support;

use changes_support::*;
use devbox_folders::*;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::Path;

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

    // Gone from disk, then the folder that held it too.
    for gone in ["holder/private", "holder"] {
        std::fs::remove_dir_all(at.root.join(gone)).expect("remove");
        assert_eq!(
            changed(&s, &view).await,
            [("mine.txt".to_owned(), FolderChangeStatus::Modified)],
            "{gone}"
        );
        for path in ["holder/private/state.db", "holder/private", "holder"] {
            assert_eq!(
                refusal(patch(&s, &view, path).await),
                FoldersError::EntryNotFound,
                "{gone} {path}"
            );
        }
    }
}

/// An index made to name files above the work tree, as `note/../../x`: each placeholder is as
/// long as the name it becomes.
fn craft(repo: &Path, names: &[(&str, &str)]) {
    let path = repo.join(".git/index");
    let mut index = std::fs::read(&path).expect("index");
    for (placeholder, name) in names {
        assert_eq!(placeholder.len(), name.len());
        let at = index
            .windows(placeholder.len())
            .position(|window| window == placeholder.as_bytes())
            .expect("entry");
        index[at..at + name.len()].copy_from_slice(name.as_bytes());
    }
    std::fs::write(path, index).expect("crafted index");
}

#[tokio::test]
async fn a_patch_never_carries_a_file_from_outside_the_folder() {
    let at = fixture();
    let repo = at.root.join("repo");
    write(&repo, "note", b"one\n");
    repository(&repo, &[]);
    std::fs::remove_file(repo.join("note")).expect("remove");
    let placeholders = [
        (
            "note/aa/bb/data/devbox/cookies.json",
            "note/../../data/devbox/cookies.json",
        ),
        (
            "note/aa/bb/outside/secret.txt",
            "note/../../outside/secret.txt",
        ),
    ];
    for (placeholder, _) in placeholders {
        write(&repo, placeholder, b"placeholder\n");
    }
    git(&repo, &["add", "-A"]);
    std::fs::remove_dir_all(repo.join("note/aa")).expect("remove");
    craft(&repo, &placeholders);
    write(&at.root, "data/devbox/cookies.json", b"PRIVATE-COOKIE\n");
    write(&at.root, "outside/secret.txt", b"OUTSIDE-SECRET\n");
    let s = FoldersService::new(vec![at.root.join("data/devbox")]);
    let view = open(&s, &repo).await;

    let answer = patch(&s, &view, "note").await;
    assert_eq!(refusal(answer), FoldersError::EntryNotFound);
}

#[tokio::test]
async fn a_folder_patch_does_not_carry_a_hard_link_to_a_private_file() {
    let at = fixture();
    write(&at.root, "private.db", b"one\n");
    std::fs::create_dir(at.root.join("docs")).expect("folder");
    std::fs::hard_link(at.root.join("private.db"), at.root.join("docs/other")).expect("link");
    repository(&at.root, &[]);
    write(&at.root, "private.db", b"PRIVATE\n");
    let s = FoldersService::new(vec![at.root.join("private.db")]);
    let view = open(&s, &at.root).await;

    let answer = patch(&s, &view, "docs").await;
    assert_eq!(refusal(answer), FoldersError::EntryNotFound);
}

/// A linked parent is a second path to what is below it, on every system: here `~/.config` is a
/// link into a repository of settings.
#[tokio::test]
async fn private_paths_below_a_linked_parent_stay_hidden_when_gone_or_links() {
    let at = fixture();
    let dotfiles = at.root.join("dotfiles");
    let unit = "config/systemd/user/devbox.service.d/override.conf";
    let wanted = "config/systemd/user/default.target.wants/devbox.service";
    let kept = "config/data/state.db";
    for path in [unit, wanted, kept, "config/mine"] {
        write(&dotfiles, path, b"one\n");
    }
    repository(&dotfiles, &[]);
    let home = at.root.join("home");
    std::fs::create_dir(&home).expect("home");
    symlink(dotfiles.join("config"), home.join(".config")).expect("link");
    let config = home.join(".config");
    // Gone, a link itself, and a private folder that is now a link.
    std::fs::remove_dir_all(config.join("systemd/user/devbox.service.d")).expect("remove");
    std::fs::remove_file(config.join("systemd/user/default.target.wants/devbox.service"))
        .expect("remove");
    symlink(
        "/nowhere",
        config.join("systemd/user/default.target.wants/devbox.service"),
    )
    .expect("link");
    std::fs::rename(config.join("data"), at.root.join("moved")).expect("move");
    symlink(at.root.join("moved"), config.join("data")).expect("link");
    write(&dotfiles, "config/mine", b"changed\n");
    let s = FoldersService::new(vec![
        config.join("systemd/user/devbox.service.d"),
        config.join("systemd/user/default.target.wants/devbox.service"),
        config.join("data"),
    ]);
    let view = open(&s, &dotfiles).await;

    let listed: Vec<_> = changed(&s, &view).await.into_iter().map(|c| c.0).collect();
    // `config/data` is the link that stands where the tracked folder was.
    assert_eq!(listed, ["config/mine"]);
    for path in [
        unit,
        wanted,
        kept,
        "config/systemd/user/devbox.service.d",
        "config/systemd/user",
        "config/systemd",
        "config",
    ] {
        assert_eq!(
            refusal(patch(&s, &view, path).await),
            FoldersError::EntryNotFound,
            "{path}"
        );
    }
}
