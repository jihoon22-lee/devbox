use super::*;

const ITEMS: Migration = Migration {
    domain: "t",
    version: 1,
    sql: "CREATE TABLE t_items (name TEXT);",
};

/// 1 is NORMAL and 2 is FULL. SQLite refuses to change it inside a transaction.
fn synchronous(tx: &Transaction<'_>) -> rusqlite::Result<i64> {
    tx.query_row("PRAGMA synchronous", [], |row| row.get(0))
}
#[tokio::test]
async fn a_durable_write_reaches_the_disk_first() {
    let d = tempfile::tempdir().expect("create fixture directory");
    let path = d.path().join("devbox.db");
    let db = Db::open(&path, &d.path().join("backups"), "1", &[ITEMS]).expect("open fixture");
    let normal = async |after: &str| {
        let (level, _) = db.write(synchronous).await.expect("ordinary write");
        assert_eq!(level, 1, "after {after}");
    };
    normal("opening").await;

    let ((level, added), rev) = db
        .write_durable(|tx| {
            let added = tx.execute("INSERT INTO t_items VALUES ('kept')", [])?;
            Ok((synchronous(tx)?, added))
        })
        .await
        .expect("durable write");
    assert_eq!((level, added, rev), (2, 1, db.rev()));
    normal("a commit").await;

    let failed = db
        .write_durable::<(), _>(|tx| {
            tx.execute("INSERT INTO t_items VALUES ('lost')", [])?;
            Err(rusqlite::Error::QueryReturnedNoRows)
        })
        .await;
    assert!(failed.is_err());
    normal("an error").await;

    let panicked = db.write_durable::<(), _>(|_| panic!("owned test panic"));
    assert!(panicked.await.is_err());
    normal("a panic").await;

    // Another writer refuses it before its transaction begins.
    db.write(|tx| tx.busy_handler(None))
        .await
        .expect("no waiting for the lock");
    let other = Connection::open(&path).expect("other writer");
    other.execute_batch("BEGIN IMMEDIATE").expect("hold it");
    assert!(db.write_durable(|_| Ok(())).await.is_err());
    other.execute_batch("ROLLBACK").expect("release it");
    normal("a refusal").await;

    let names: String = db
        .read(|tx| tx.query_row("SELECT group_concat(name) FROM t_items", [], |r| r.get(0)))
        .await
        .expect("names");
    assert_eq!(names, "kept");
}
