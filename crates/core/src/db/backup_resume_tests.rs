//! A stop between the link of a finished backup and its receipt.
use super::*;

const V1: Migration = Migration {
    domain: "t",
    version: 1,
    sql: "CREATE TABLE t_items (name TEXT);",
};
const V2: Migration = Migration {
    domain: "t",
    version: 2,
    sql: "ALTER TABLE t_items ADD COLUMN extra TEXT;",
};
const V3: Migration = Migration {
    domain: "t",
    version: 3,
    sql: "CREATE TABLE t_more (id INTEGER);",
};

/// What `backup_at` leaves when the process ends right after the link: the finished
/// copy under both names, its receipt still staged, and the receipt of the backup before.
fn interrupted() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("owned fixture");
    let db = root.path().join("devbox.db");
    let backups = root.path().join("backups");
    drop(Db::open(&db, &backups, "1", &[V1]).expect("first version"));
    drop(Db::open(&db, &backups, "2", &[V1, V2]).expect("second version"));
    let temporary = backups.join(".devbox-backup-4711-0.tmp");
    Connection::open(&db)
        .expect("database")
        .execute(
            "VACUUM INTO ?1",
            [temporary.to_str().expect("UTF-8 fixture")],
        )
        .expect("finished copy");
    std::fs::hard_link(&temporary, backups.join("devbox-pre-3.db")).expect("linked target");
    std::fs::write(
        temporary.with_extension("receipt"),
        r#"{"name":"devbox-pre-3.db","batch":[["t",1],["t",2],["t",3]]}"#,
    )
    .expect("staged receipt");
    root
}

fn names(backups: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(backups)
        .expect("backups")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .into_string()
                .expect("name")
        })
        .collect();
    names.sort();
    names
}

fn items(database: &Path) -> Vec<String> {
    let conn = Connection::open(database).expect("database");
    let mut query = conn.prepare("SELECT name FROM t_items").expect("query");
    query
        .query_map([], |row| row.get(0))
        .expect("rows")
        .collect::<rusqlite::Result<_>>()
        .expect("names")
}

#[test]
fn an_error_after_the_link_keeps_the_proof_for_the_next_start() {
    let root = tempfile::tempdir().expect("owned fixture");
    let db = root.path().join("devbox.db");
    let backups = root.path().join("backups");
    drop(Db::open(&db, &backups, "1", &[V1]).expect("first version"));
    drop(Db::open(&db, &backups, "2", &[V1, V2]).expect("second version"));

    FAIL_SYNC.set(true);
    let failed = Db::open(&db, &backups, "3", &[V1, V2, V3]);
    FAIL_SYNC.set(false);
    assert!(failed.is_err());

    drop(Db::open(&db, &backups, "3", &[V1, V2, V3]).expect("the next start"));
    assert_eq!(names(&backups), [".devbox-backup", "devbox-pre-3.db"]);
}

#[test]
fn a_stop_between_the_link_and_its_receipt_does_not_block_the_next_start() {
    let root = interrupted();
    let db = root.path().join("devbox.db");
    let backups = root.path().join("backups");
    // Somebody went back to the old version and worked before this start.
    Connection::open(&db)
        .expect("database")
        .execute("INSERT INTO t_items(name) VALUES('since')", [])
        .expect("later work");

    drop(Db::open(&db, &backups, "3", &[V1, V2, V3]).expect("the next start"));

    assert_eq!(names(&backups), [".devbox-backup", "devbox-pre-3.db"]);
    assert_eq!(items(&backups.join("devbox-pre-3.db")), ["since"]);
    let receipt = std::fs::read_to_string(backups.join(".devbox-backup")).expect("receipt");
    assert!(receipt.contains("devbox-pre-3.db"), "{receipt}");
}

#[test]
fn a_retake_that_fails_once_is_tried_again_by_the_next_start() {
    let root = interrupted();
    let db = root.path().join("devbox.db");
    let backups = root.path().join("backups");
    Connection::open(&db)
        .expect("database")
        .execute("INSERT INTO t_items(name) VALUES('since')", [])
        .expect("later work");

    FAIL_COPY.set(true);
    let failed = Db::open(&db, &backups, "3", &[V1, V2, V3]);
    FAIL_COPY.set(false);
    assert!(failed.is_err());
    // The backup before stays until a new one is published.
    assert!(backups.join("devbox-pre-2.db").is_file());

    drop(Db::open(&db, &backups, "3", &[V1, V2, V3]).expect("the next start"));
    assert_eq!(names(&backups), [".devbox-backup", "devbox-pre-3.db"]);
    assert_eq!(items(&backups.join("devbox-pre-3.db")), ["since"]);
}

#[test]
fn a_file_of_the_same_name_that_devbox_did_not_make_is_still_refused() {
    let root = interrupted();
    let db = root.path().join("devbox.db");
    let backups = root.path().join("backups");
    let target = backups.join("devbox-pre-3.db");
    // The same name and staged files, but not the file the staged copy was linked to.
    std::fs::remove_file(&target).expect("unlink fixture");
    std::fs::write(&target, b"somebody else's").expect("foreign file");
    let before = names(&backups);

    assert!(Db::open(&db, &backups, "3", &[V1, V2, V3]).is_err());

    assert_eq!(names(&backups), before);
    assert_eq!(
        std::fs::read(target).expect("foreign file"),
        b"somebody else's"
    );
}

#[test]
fn work_after_publication_before_first_commit_is_backed_up() {
    let root = tempfile::tempdir().expect("fixture");
    let db = root.path().join("db");
    let backups = root.path().join("backups");
    drop(Db::open(&db, &backups, "1", &[V1]).expect("old"));
    let broken = Migration {
        sql: "INVALID SQL",
        ..V2
    };
    assert!(Db::open(&db, &backups, "2", &[V1, broken]).is_err());
    let old = Db::open(&db, &backups, "1", &[V1]).expect("old again");
    drop(old);
    Connection::open(&db).expect("db").execute_batch("INSERT INTO t_items VALUES('later'); UPDATE core_meta SET value=value+1 WHERE key='rev';").expect("work");
    drop(Db::open(&db, &backups, "2", &[V1, V2]).expect("upgrade"));
    assert_eq!(items(&backups.join("devbox-pre-2.db")), ["later"]);
    assert_eq!(names(&backups).len(), 3);
}

#[test]
fn another_source_with_the_same_batch_and_revision_has_its_own_backup() {
    let root = tempfile::tempdir().expect("fixture");
    let backups = root.path().join("backups");
    for name in ["one", "two"] {
        let db = root.path().join(name);
        drop(Db::open(&db, &backups, "1", &[V1]).expect("old"));
        Connection::open(&db)
            .expect("db")
            .execute("INSERT INTO t_items VALUES(?)", [name])
            .expect("work");
        drop(Db::open(&db, &backups, "2", &[V1, V2]).expect("upgrade"));
        assert_eq!(items(&backups.join("devbox-pre-2.db")), [name]);
    }
    assert_eq!(names(&backups).len(), 3);
}
