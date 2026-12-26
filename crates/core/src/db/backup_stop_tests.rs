//! Stop the backup without running its error cleanup, as on process exit.
use super::*;
use std::fs;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Stop {
    Reserve,
    Copy,
    Sync,
    Receipt,
    Link,
    Replace,
    Publish,
    Retain,
}
thread_local!(static STOP: std::cell::Cell<Option<Stop>> = const { std::cell::Cell::new(None) });

pub(super) fn at(point: Stop) {
    if STOP.get() == Some(point) {
        STOP.set(None);
        panic!("interrupted {point:?}");
    }
}

const STEPS: [Migration; 3] = [
    Migration {
        domain: "t",
        version: 1,
        sql: "CREATE TABLE t (v);",
    },
    Migration {
        domain: "t",
        version: 2,
        sql: "INSERT INTO t VALUES ('before');",
    },
    Migration {
        domain: "t",
        version: 3,
        sql: "UPDATE t SET v='after';",
    },
];

fn open(root: &Path, version: &str, count: usize) -> Result<Db, CoreError> {
    Db::open(
        &root.join("devbox.db"),
        &root.join("backups"),
        version,
        &STEPS[..count],
    )
}

fn interrupted(point: Stop) -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("fixture");
    drop(open(root.path(), "1", 1).expect("first"));
    let version = if point == Stop::Replace { "3" } else { "2" };
    drop(open(root.path(), version, 2).expect("second"));
    STOP.set(Some(point));
    assert!(std::panic::catch_unwind(|| open(root.path(), "3", 3)).is_err());
    assert_eq!(STOP.get(), None);
    root
}

fn starts_twice(root: &Path) {
    let backup = root.join("backups/devbox-pre-3.db");
    let value = |path: &Path| -> String {
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("database")
            .query_row("SELECT v FROM t", [], |r| r.get(0))
            .expect("value")
    };
    drop(open(root, "3", 3).expect("resume"));
    let before = fs::read(&backup).expect("snapshot");
    drop(open(root, "3", 3).expect("normal"));
    assert_eq!(fs::read(&backup).expect("unchanged snapshot"), before);
    assert_eq!(value(&backup), "before");
    assert_eq!(value(&root.join("devbox.db")), "after");
}

#[test]
fn two_starts_after_each_interruption_keep_the_pre_upgrade_snapshot() {
    use Stop::*;
    for point in [Reserve, Copy, Sync, Receipt, Link, Replace, Publish, Retain] {
        let root = interrupted(point);
        starts_twice(root.path());
        let dir = root.path().join("backups");
        assert!(!dir.join("devbox-pre-2.db").exists(), "{point:?}");
        if matches!(point, Link | Publish | Retain) {
            for entry in fs::read_dir(&dir).expect("backups") {
                let name = entry.expect("backup").file_name();
                assert!(!name.to_string_lossy().ends_with(".tmp"), "{point:?}");
            }
        }
    }
}

#[test]
fn a_replacement_before_the_next_backup_is_never_retired() {
    let root = tempfile::tempdir().expect("fixture");
    drop(open(root.path(), "1", 1).expect("first"));
    drop(open(root.path(), "2", 2).expect("second"));
    let dir = root.path().join("backups");
    let old = dir.join("devbox-pre-2.db");
    fs::rename(&old, dir.join("saved")).expect("keep original fixture");
    fs::write(&old, b"unrelated").expect("replacement");
    starts_twice(root.path());
    assert_eq!(fs::read(old).expect("replacement preserved"), b"unrelated");
}

#[test]
fn a_receipt_without_snapshot_proof_cannot_retire_the_backup() {
    let root = tempfile::tempdir().expect("fixture");
    drop(open(root.path(), "1", 1).expect("first"));
    drop(open(root.path(), "2", 2).expect("second"));
    let dir = root.path().join("backups");
    let path = dir.join(".devbox-backup");
    let mut receipt: Receipt =
        serde_json::from_slice(&fs::read(&path).expect("read")).expect("receipt");
    receipt.published = None;
    fs::write(path, serde_json::to_vec(&receipt).expect("encode")).expect("old receipt");
    starts_twice(root.path());
    assert!(dir.join("devbox-pre-2.db").is_file());
}

#[test]
fn a_replacement_for_the_old_backup_is_never_retired() {
    let root = interrupted(Stop::Publish);
    let dir = root.path().join("backups");
    let old = dir.join("devbox-pre-2.db");
    fs::rename(&old, dir.join("saved")).expect("keep original fixture");
    fs::write(&old, b"unrelated").expect("replacement");
    starts_twice(root.path());
    assert_eq!(fs::read(old).expect("replacement preserved"), b"unrelated");
}

#[test]
fn reused_staging_names_are_skipped_and_left_intact() {
    let root = tempfile::tempdir().expect("fixture");
    drop(open(root.path(), "1", 1).expect("first"));
    drop(open(root.path(), "2", 2).expect("second"));
    let dir = root.path().join("backups");
    let names = ["0.tmp", "1.receipt"]
        .map(|suffix| dir.join(format!(".devbox-backup-{}-{suffix}", std::process::id())));
    for file in &names {
        fs::write(file, b"not ours").expect("foreign");
    }
    starts_twice(root.path());
    for file in names {
        assert_eq!(fs::read(file).expect("foreign"), b"not ours");
    }
}
