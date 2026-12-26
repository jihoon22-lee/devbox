use devbox_core::{Db, IndexDb};
use rusqlite::{Connection, Error, ffi};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};

const SQL: &str = "CREATE TABLE notes_files (title TEXT);";
type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn short_index_replaces_one_broken_set_and_replays_every_domain() -> Test {
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let path = dir.join("index.db");
    for suffix in ["", "-wal", "-shm"] {
        fs::write(dir.join(format!("index.db.broken{suffix}")), "previous")?;
        fs::write(
            dir.join(format!("index.db{suffix}")),
            format!("damaged{suffix}"),
        )?;
    }
    let index = IndexDb::open(&path)?;
    for suffix in ["", "-wal", "-shm"] {
        let quarantined = dir.join(format!("index.db.broken{suffix}"));
        assert_eq!(fs::read_to_string(quarantined)?, format!("damaged{suffix}"));
    }
    assert_eq!(path.metadata()?.mode() & 0o777, 0o600);
    assert!(index.ensure_domain("notes", 1, SQL)?);
    assert!(index.ensure_domain("api", 1, "CREATE TABLE api_base (v);")?);
    assert!(index.ensure_domain("search", 1, "CREATE TABLE search_docs (v);")?);
    assert!(!IndexDb::open(&path)?.ensure_domain("notes", 1, SQL)?);
    Ok(())
}

#[tokio::test]
async fn actual_damage_in_a_middle_page_is_rebuilt() -> Test {
    let root = tempfile::tempdir()?;
    let path = root.path().join("index.db");
    Connection::open(&path)?.execute_batch(
        "PRAGMA page_size=4096; CREATE TABLE notes_files (v);
        WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<100)
        INSERT INTO notes_files SELECT randomblob(3000) FROM n;",
    )?;
    let mut bytes = fs::read(&path)?;
    let offset = bytes.len() / 4096 / 2 * 4096;
    bytes[offset..offset + 4096].fill(0);
    fs::write(&path, bytes)?;
    let index = IndexDb::open(&path)?;
    assert!(!root.path().join("index.db.broken").exists());
    let read = index
        .write(|tx| {
            tx.query_row("SELECT sum(length(v)) FROM notes_files", [], |r| {
                r.get::<_, i64>(0)
            })
        })
        .await;
    assert!(read.is_err());
    assert!(root.path().join("index.db.rebuild").exists());
    drop(index);
    assert!(IndexDb::open(&path)?.ensure_domain("notes", 1, SQL)?);
    Ok(())
}

#[test]
fn index_recovery_preserves_an_unowned_staging_name() -> Test {
    for damaged in [false, true] {
        let root = tempfile::tempdir()?;
        let path = root.path().join("index.db");
        let other = root.path().join("index.db.new");
        let occupied = root
            .path()
            .join(format!(".devbox-index-{}-0.tmp", std::process::id()));
        fs::write(&occupied, "occupied")?;
        fs::write(&other, "unrelated")?;
        if damaged {
            fs::write(&path, "damaged")?;
        }
        IndexDb::open(&path)?;
        assert_eq!(fs::read(&other)?, b"unrelated");
        assert_eq!(fs::read(&occupied)?, b"occupied");
    }
    Ok(())
}

#[test]
fn index_recovery_never_waits_for_a_wal_writer() -> Test {
    use std::os::unix::fs::FileTypeExt;
    let root = tempfile::tempdir()?;
    let path = root.path().join("index.db");
    fs::write(&path, [])?;
    let wal = root.path().join("index.db-wal");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&wal)
            .status()?
            .success()
    );
    let (send, receive) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let _ = send.send(IndexDb::open(&path));
    });
    let opened = receive.recv_timeout(std::time::Duration::from_secs(5));
    if opened.is_err() {
        // Release a blocked reader before failing the regression.
        let mut pipe = fs::OpenOptions::new().read(true).write(true).open(&wal)?;
        std::io::Write::write_all(&mut pipe, b"x")?;
    }
    worker.join().expect("index worker");
    opened??;
    assert!(
        root.path()
            .join("index.db.broken-wal")
            .metadata()?
            .file_type()
            .is_fifo()
    );
    Ok(())
}

#[test]
fn unreadable_wal_is_set_aside() -> Test {
    let root = tempfile::tempdir()?;
    let path = root.path().join("index.db");
    let wal = root.path().join("index.db-wal");
    Connection::open(&path)?.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE t(v);")?;
    fs::write(&wal, "bad wal")?;
    fs::set_permissions(&wal, fs::Permissions::from_mode(0o000))?;
    assert!(IndexDb::open(&path)?.ensure_domain("notes", 1, SQL)?);
    assert!(root.path().join("index.db.broken-wal").is_file());
    Ok(())
}

#[test]
fn the_durable_database_is_never_quarantined() -> Test {
    let root = tempfile::tempdir()?;
    let path = root.path().join("devbox.db");
    fs::write(&path, "unreadable original")?;
    assert!(Db::open(&path, &root.path().join("backups"), "1", &[]).is_err());
    assert!(IndexDb::open(&path).is_err());
    assert_eq!(fs::read(path)?, b"unreadable original");
    assert!(!root.path().join("devbox.db.broken").exists());
    Ok(())
}

#[tokio::test]
async fn a_corrupt_read_only_requests_rebuild_on_restart() -> Test {
    for writer in [false, true] {
        let root = tempfile::tempdir()?;
        let path = root.path().join("index.db");
        let marker = root.path().join("index.db.rebuild");
        let broken = root.path().join("index.db.broken");
        let index = IndexDb::open(&path)?;
        index.ensure_domain("notes", 1, SQL)?;
        let inode = path.metadata()?.ino();
        for code in [ffi::SQLITE_FULL, ffi::SQLITE_CORRUPT_VTAB] {
            let error = Error::SqliteFailure(ffi::Error::new(code), None);
            let result = if writer {
                index.write::<(), _>(move |_| Err(error)).await
            } else {
                index.read::<(), _>(move |_| Err(error)).await
            };
            assert!(result.is_err());
            assert_eq!(path.metadata()?.ino(), inode);
            assert!(!broken.exists());
            assert_eq!(marker.exists(), code != ffi::SQLITE_FULL);
        }
        drop(index);
        assert!(IndexDb::open(&path)?.ensure_domain("notes", 1, SQL)?);
        assert_eq!(broken.metadata()?.ino(), inode);
        assert!(!marker.exists());
    }
    Ok(())
}

#[test]
fn corruption_during_domain_initialization_requests_a_fresh_index() -> Test {
    let root = tempfile::tempdir()?;
    let path = root.path().join("index.db");
    let index = IndexDb::open(&path)?;
    index.ensure_domain("notes", 1, SQL)?;
    let check = |index: &IndexDb| {
        index.ensure_domain_with_replay("notes", 1, SQL, |_| {
            Err(Error::SqliteFailure(
                ffi::Error::new(ffi::SQLITE_CORRUPT),
                None,
            ))
        })
    };
    assert!(check(&index).is_err());
    assert!(root.path().join("index.db.rebuild").is_file());
    drop(index);
    let (_, replay) = IndexDb::open_with_domains(&path, |db| db.ensure_domain("notes", 1, SQL))?;
    assert!(replay);
    let mut attempts = 0;
    let (_, replay) = IndexDb::open_with_domains(&path, |db| {
        attempts += 1;
        check(db)
    })?;
    assert!(replay);
    assert_eq!(attempts, 2);
    Ok(())
}

#[test]
fn linked_index_never_opens_the_original() -> Test {
    for hard in [false, true] {
        let root = tempfile::tempdir()?;
        let db = root.path().join("devbox.db");
        let path = root.path().join("index.db");
        Connection::open(&db)?
            .execute_batch("CREATE TABLE search_saved(v); INSERT INTO search_saved VALUES (1);")?;
        let original = fs::read(&db)?;
        if hard {
            fs::hard_link(&db, &path)?;
        } else {
            std::os::unix::fs::symlink(&db, &path)?;
        }
        IndexDb::open(&path)?.ensure_domain("search", 1, "CREATE TABLE search_docs(v);")?;
        assert!(fs::read(&db)? == original);
        assert!(
            root.path()
                .join("index.db.broken")
                .symlink_metadata()
                .is_ok()
        );
    }
    Ok(())
}

#[test]
fn interrupted_rotation_never_reuses_live_sidecars() -> Test {
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let path = dir.join("index.db");
    fs::write(&path, "damaged")?;
    fs::write(dir.join("index.db-wal"), "wal")?;
    let block = dir.join("index.db.broken-wal");
    fs::create_dir(&block)?;
    assert!(IndexDb::open(&path).is_err());
    assert!(!path.exists());
    fs::remove_dir(&block)?;
    IndexDb::open(&path)?;
    assert!(!block.exists());
    Ok(())
}

#[test]
fn empty_or_stale_marker_is_a_rebuild_request() -> Test {
    for hint in ["", "stale"] {
        let root = tempfile::tempdir()?;
        let path = root.path().join("index.db");
        let marker = root.path().join("index.db.rebuild");
        fs::write(&path, [])?;
        fs::write(&marker, hint)?;
        IndexDb::open(&path)?;
        assert!(!marker.exists());
        assert!(root.path().join("index.db.broken").exists());
    }
    Ok(())
}
