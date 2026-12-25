//! The way back to 1.0.5, as README.md and docs/guide.md tell a person to do it.
use crate::{
    MIGRATIONS,
    owner_schema_tests::{Records, Rows, VERSION, migrations, number, open},
};
use rusqlite::Connection;
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Work of 1.1.0 that a file of 1.0.5 has no room for.
const PERSONAL: &str = "INSERT INTO runtime_definitions(owner,project_id,id,body)
    VALUES('personal',NULL,'since','{}')";
/// Work done with 1.0.5 after the way back.
const LATER: &str = "UPDATE runtime_runs SET started_ms=started_ms+1";

/// A data folder that 1.0.5 has written to.
struct Install {
    records: Records,
    before: Vec<Rows>,
}

impl Install {
    async fn load() -> Self {
        let records = Records::load().await;
        let before = records.rows();
        let install = Self { records, before };
        install.closed();
        install
    }
    fn dir(&self) -> &Path {
        self.records.dir.path()
    }
    fn file(&self, name: &str) -> PathBuf {
        self.dir().join(name)
    }
    fn backup(&self) -> PathBuf {
        self.file("backups/devbox-pre-1.1.0.db")
    }
    /// A database that is closed in order takes its log away.
    fn closed(&self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.file("db-wal").exists() {
            assert!(Instant::now() < deadline, "the database closes");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    /// 1.1.0 starts and stops.
    fn run_new(&self) {
        drop(open(self.dir(), &migrations(MIGRATIONS)).expect("1.1.0 opens it"));
        self.closed();
    }
    /// 1.0.5 starts and stops.
    fn run_old(&self) {
        drop(open(self.dir(), &migrations(&MIGRATIONS[..5])).expect("1.0.5 opens it"));
        self.closed();
    }
    /// 1.0.5 opens no updated file, and says so.
    fn refused_by_old(&self) {
        let error = open(self.dir(), &migrations(&MIGRATIONS[..5]))
            .err()
            .expect("1.0.5 refuses it")
            .to_string();
        assert!(error.contains("newer than supported"), "{error}");
    }
    fn write(&self, sql: &str) {
        let connection = Connection::open(self.file("db")).expect("database");
        assert_ne!(connection.execute(sql, []).expect("work"), 0);
    }
    fn put_aside(&self, names: &[&str]) {
        fs::create_dir_all(self.file("aside")).expect("another folder");
        for name in names {
            match fs::rename(self.file(name), self.file("aside").join(name)) {
                Err(e) if *name == "db" || e.kind() != ErrorKind::NotFound => panic!("{name}: {e}"),
                _ => {}
            }
        }
    }
}

fn version(file: &Path) -> i64 {
    number(&Connection::open(file).expect("database"), VERSION)
}

#[tokio::test]
async fn the_moved_backup_is_1_0_5_again_and_the_next_update_makes_a_new_one() {
    let it = Install::load().await;
    it.run_new();
    it.write(PERSONAL);
    it.refused_by_old();

    it.put_aside(&["db", "db-wal", "db-shm"]);
    fs::rename(it.backup(), it.file("db")).expect("the backup moves into place");
    it.run_old();
    assert_eq!(version(&it.file("db")), 5);
    assert_eq!(it.records.rows(), it.before);
    it.write(LATER);
    let since = it.records.rows();
    assert_ne!(since, it.before);

    it.run_new();
    assert_eq!(version(&it.file("db")), 7);
    assert_eq!(it.records.rows(), since);
    assert_eq!(version(&it.backup()), 5);
    assert_eq!(it.records.rows_of(&it.backup()), since);
    // What 1.1.0 had written is still in the other folder.
    let aside = Connection::open(it.file("aside/db")).expect("database");
    let personal = "SELECT count(*) FROM runtime_definitions WHERE owner='personal'";
    assert_eq!(number(&aside, personal), 1);
}

/// Why it is moved and not copied.
#[tokio::test]
async fn a_backup_left_in_its_place_is_not_made_again() {
    let it = Install::load().await;
    it.run_new();
    it.put_aside(&["db", "db-wal", "db-shm"]);
    fs::copy(it.backup(), it.file("db")).expect("the backup is copied");
    it.run_old();
    it.write(LATER);
    it.run_new();
    assert_ne!(it.records.rows(), it.before);
    assert_eq!(it.records.rows_of(&it.backup()), it.before);
}

/// Why the log moves with the database. It is there after a daemon that did not end in order, and
/// SQLite reads it into whatever file has the name now, page by page.
#[tokio::test]
async fn a_log_left_behind_is_read_into_the_restored_file() {
    let it = Install::load().await;
    let running = open(it.dir(), &migrations(MIGRATIONS)).expect("1.1.0 runs");
    // Writes every page into the log. One that has only some of them gives a mixture with the
    // pages of the restored file, and what 1.0.5 then says depends on which ones they are.
    let database = Connection::open(it.file("db")).expect("database");
    database.execute_batch("VACUUM").expect("a whole log");
    drop(database);
    let log = fs::read(it.file("db-wal")).expect("the log of a running daemon");
    drop(running);
    it.closed();

    it.put_aside(&["db", "db-shm"]);
    fs::rename(it.backup(), it.file("db")).expect("the backup moves into place");
    fs::write(it.file("db-wal"), log).expect("the log of a killed daemon");
    it.refused_by_old();

    it.put_aside(&["db-wal", "db-shm"]);
    it.run_old();
    assert_eq!(it.records.rows(), it.before);
}
