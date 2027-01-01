//! Schema 7 adds only empty tables. The old rows are still the old daemon's.
use super::*;

fn old_database() -> OwnedDb {
    let six = &crate::MIGRATIONS[..6];
    let owned = OwnedDb {
        root: tempfile::tempdir().expect("folder"),
    };
    owned.open(six).expect("schema 6");
    let db = owned.connect();
    db.execute_batch("
        INSERT INTO agents_tasks(id,state,updated_ms,body) VALUES ('a','idle',3,'{'), ('b','idle',4,'{}');
        INSERT INTO agents_chats(id,generation,applied_seq,change,body) VALUES ('a',1,1,1,'bad');
        INSERT INTO agents_items VALUES ('a',1,'k',1,'command',0,'{oops');
        INSERT INTO agents_presets VALUES ('p','test',2,' body ');").expect("old rows");
    owned
}

fn rows(db: &Connection) -> Vec<(String, String)> {
    db.prepare(
        "SELECT id,body FROM agents_tasks UNION ALL SELECT id,body FROM agents_chats
            UNION ALL SELECT key,body FROM agents_items UNION ALL SELECT id,body FROM agents_presets
            ORDER BY 1,2",
    )
    .expect("query")
    .query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })
    .expect("rows")
    .collect::<rusqlite::Result<Vec<_>>>()
    .expect("values")
}

#[test]
fn a_failed_seventh_migration_keeps_the_sixth_schema() {
    let owned = old_database();
    let db = owned.connect();
    db.execute_batch(
        "CREATE TABLE agents_news(old TEXT); INSERT INTO agents_news VALUES ('keep');",
    )
    .expect("collision");
    let before = rows(&db);
    drop(db);
    assert!(owned.open(crate::MIGRATIONS).is_err());
    let db = owned.connect();
    assert_eq!(count(&db, AGENTS_VERSION), 6);
    assert_eq!(rows(&db), before);
    assert_eq!(
        count(&db, "SELECT count(*) FROM agents_news WHERE old='keep'"),
        1
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM sqlite_master WHERE name IN
        ('agents_lines','agents_delegation','agents_children','agents_calls',
         'agents_delegation_line','agents_children_line')"
        ),
        0
    );
}

#[test]
fn the_seventh_schema_keeps_every_row() {
    let six = &crate::MIGRATIONS[..6];
    let owned = old_database();
    let db = owned.connect();
    let before = rows(&db);
    assert_eq!(before.len(), 5);
    drop(db);
    for _ in 0..2 {
        let db = owned.upgrade();
        assert_eq!(count(&db, AGENTS_VERSION), CURRENT_VERSION);
        assert_eq!(rows(&db), before);
        assert_eq!(
            count(
                &db,
                "SELECT count(*) FROM sqlite_master WHERE name IN
            ('agents_lines','agents_delegation','agents_children','agents_calls','agents_news',
            'agents_delegation_line','agents_children_line','agents_news_task','agents_news_unread')"
            ),
            9
        );
    }
    let refused = owned.open(six).err().expect("old daemon refused");
    assert!(refused.to_string().contains("newer than supported"));
    assert_eq!(rows(&owned.connect()), before);
    let backup = Connection::open(owned.backups().join("devbox-pre-test.db")).expect("backup");
    assert_eq!(count(&backup, AGENTS_VERSION), 6);
    assert_eq!(rows(&backup), before);
}

#[test]
fn the_count_belongs_to_the_line() {
    use crate::delegation::store::{delegation, forget_unused_line};
    let owned = OwnedDb {
        root: tempfile::tempdir().expect("folder"),
    };
    let mut db = owned.upgrade();
    let tx = db.transaction().expect("transaction");
    tx.execute("INSERT INTO agents_lines VALUES ('line',3)", [])
        .expect("line");
    let add = |parent: &str| {
        tx.execute(
            "INSERT INTO agents_tasks(id,state,updated_ms,body) VALUES (?1,'idle',1,'{}')",
            [parent],
        )
        .expect("task");
        tx.execute(r#"INSERT INTO agents_delegation VALUES (?1,'line',1,0,'{"next":1,"pairs":[],"refused":null}')"#,[parent]).expect("parent");
    };
    let remove = |parent: &str| {
        tx.execute("DELETE FROM agents_delegation WHERE parent=?1", [parent])
            .expect("unlink");
        tx.execute("DELETE FROM agents_tasks WHERE id=?1", [parent])
            .expect("delete");
        forget_unused_line(&tx, "line").expect("cleanup");
        assert!(delegation(&tx, parent).expect("read").is_none());
    };
    let used = |parent: &str| {
        let row = delegation(&tx, parent).expect("read").expect("parent");
        assert_eq!(row.parent, parent);
        assert_eq!((row.version, row.enabled, row.stored.next), (1, false, 1));
        tx.query_row(
            "SELECT used FROM agents_lines WHERE line=?1",
            [row.line],
            |row| row.get::<_, u32>(0),
        )
        .expect("used")
    };
    add("A");
    add("A′");
    remove("A");
    assert_eq!(used("A′"), 3);
    add("A″");
    remove("A′");
    assert_eq!(used("A″"), 3);
    remove("A″");
    assert_eq!(count(&tx, "SELECT count(*) FROM agents_lines"), 0);
}
