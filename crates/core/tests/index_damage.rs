use devbox_core::{Db, IndexDb};
use rusqlite::{Connection, Error, ffi};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};

const SQL: &str = "CREATE TABLE notes_files (title TEXT);";

#[test]
fn short_index_replaces_one_broken_set_and_replays_every_domain() {
    let root = tempfile::tempdir().expect("fixture");
    let dir = root.path();
    let path = dir.join("index.db");
    for suffix in ["", "-wal", "-shm"] {
        fs::write(dir.join(format!("index.db.broken{suffix}")), "previous").expect("older set");
        fs::write(
            dir.join(format!("index.db{suffix}")),
            format!("damaged{suffix}"),
        )
        .expect("damage");
    }
    let index = IndexDb::open(&path).expect("recovered");
    for suffix in ["", "-wal", "-shm"] {
        let quarantined = dir.join(format!("index.db.broken{suffix}"));
        assert_eq!(
            fs::read_to_string(quarantined).expect("retained"),
            format!("damaged{suffix}")
        );
    }
    assert_eq!(path.metadata().expect("replacement").mode() & 0o777, 0o600);
    for (domain, sql) in [
        ("notes", SQL),
        ("api", "CREATE TABLE api_base (v);"),
        ("search", "CREATE TABLE search_docs (v);"),
    ] {
        assert!(index.ensure_domain(domain, 1, sql).expect("replay"));
    }
    let again = IndexDb::open(&path).expect("second start");
    assert!(
        !again
            .ensure_domain("notes", 1, SQL)
            .expect("already current")
    );
}

#[test]
fn actual_damage_in_a_middle_page_is_rebuilt() {
    let root = tempfile::tempdir().expect("fixture");
    let path = root.path().join("index.db");
    let conn = Connection::open(&path).expect("create");
    conn.execute_batch(
        "PRAGMA page_size=4096; CREATE TABLE notes_files (v);
    WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<100)
    INSERT INTO notes_files SELECT randomblob(3000) FROM n;",
    )
    .expect("populate");
    drop(conn);
    let mut bytes = fs::read(&path).expect("index");
    let offset = bytes.len() / 4096 / 2 * 4096;
    bytes[offset..offset + 4096].fill(0);
    fs::write(&path, &bytes).expect("damage");
    let index = IndexDb::open(&path).expect("rebuild");
    assert_eq!(
        fs::read(root.path().join("index.db.broken")).expect("damaged index"),
        bytes
    );
    assert!(index.ensure_domain("notes", 1, SQL).expect("replay"));
}

#[test]
fn unreadable_wal_is_set_aside() {
    let root = tempfile::tempdir().expect("fixture");
    let path = root.path().join("index.db");
    let wal = root.path().join("index.db-wal");
    let conn = Connection::open(&path).expect("create");
    conn.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE t(v);")
        .expect("wal");
    drop(conn);
    fs::write(&wal, "bad wal").expect("damage");
    fs::set_permissions(&wal, fs::Permissions::from_mode(0o000)).expect("unreadable");
    let index = IndexDb::open(&path).expect("rebuild");
    assert!(root.path().join("index.db.broken-wal").is_file());
    assert!(index.ensure_domain("notes", 1, SQL).expect("replay"));
}

#[test]
fn the_durable_database_is_never_quarantined() {
    let root = tempfile::tempdir().expect("fixture");
    let path = root.path().join("devbox.db");
    fs::write(&path, "unreadable original").expect("original");
    assert!(Db::open(&path, &root.path().join("backups"), "1", &[]).is_err());
    assert!(IndexDb::open(&path).is_err());
    assert_eq!(fs::read(path).expect("original"), b"unreadable original");
    assert!(!root.path().join("devbox.db.broken").exists());
}

#[tokio::test]
async fn a_corrupt_read_only_requests_rebuild_on_restart() {
    let root = tempfile::tempdir().expect("fixture");
    let path = root.path().join("index.db");
    let index = IndexDb::open(&path).expect("index");
    index.ensure_domain("notes", 1, SQL).expect("notes");
    let inode = path.metadata().expect("file").ino();
    for code in [ffi::SQLITE_FULL, ffi::SQLITE_CORRUPT_VTAB] {
        let error = Error::SqliteFailure(ffi::Error::new(code), None);
        assert!(index.read::<(), _>(move |_| Err(error)).await.is_err());
        assert_eq!(path.metadata().expect("still live").ino(), inode);
        assert!(!root.path().join("index.db.broken").exists());
        if code == ffi::SQLITE_FULL {
            assert!(!root.path().join("index.db.rebuild").exists());
        }
    }
    drop(index);
    let next = IndexDb::open(&path).expect("reopen");
    assert!(next.ensure_domain("notes", 1, SQL).expect("replay"));
    assert_eq!(
        root.path()
            .join("index.db.broken")
            .metadata()
            .expect("old file")
            .ino(),
        inode
    );
    assert!(!root.path().join("index.db.rebuild").exists());
}

#[test]
fn corruption_during_domain_initialization_requests_a_fresh_index() {
    let root = tempfile::tempdir().expect("fixture");
    let path = root.path().join("index.db");
    let index = IndexDb::open(&path).expect("index");
    index.ensure_domain("notes", 1, SQL).expect("notes");
    let result = index.ensure_domain_with_replay("notes", 1, SQL, |_| {
        Err(Error::SqliteFailure(
            ffi::Error::new(ffi::SQLITE_CORRUPT),
            None,
        ))
    });
    assert!(result.is_err());
    assert!(root.path().join("index.db.rebuild").is_file());
    drop(index);
    let (_, replay) =
        IndexDb::open_with_domains(&path, |index| index.ensure_domain("notes", 1, SQL))
            .expect("fresh index");
    assert!(replay);

    let mut attempts = 0;
    let (_, replay) = IndexDb::open_with_domains(&path, |index| {
        attempts += 1;
        index.ensure_domain_with_replay("notes", 1, SQL, |_| {
            Err(Error::SqliteFailure(
                ffi::Error::new(ffi::SQLITE_CORRUPT),
                None,
            ))
        })
    })
    .expect("retry setup after a corrupt domain read");
    assert!(replay);
    assert_eq!(attempts, 2);
}
