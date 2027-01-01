//! Queue counts should depend on unfinished work alone. Upgrades and
//! restarts must never submit, remove or rewrite a saved instruction.
use super::*;
use crate::chat::store as chats;

fn previous() -> OwnedDb {
    let owned = OwnedDb {
        root: tempfile::tempdir().expect("folder"),
    };
    owned.open(&crate::MIGRATIONS[..7]).expect("schema 7");
    let db = owned.connect();
    db.execute_batch("
        INSERT INTO agents_tasks(id,state,updated_ms,body) VALUES ('a','idle',3,'{}'),('b','idle',4,'{}');
        INSERT INTO agents_chats(id,generation,applied_seq,change,body) VALUES ('a',1,1,1,'{}'),('b',1,1,1,'{}');
        INSERT INTO agents_instructions VALUES
          ('s','a',3,'sending',1,'h','{'),('q','a',2,'queued',2,'h','{}'),('u','a',1,'unknown',1,'h','{}'),
          ('r','a',4,'refused',1,'h','{}'),('w','a',5,'withdrawn',1,'h','{}'),('b','b',1,'queued',3,'h','{}');
        WITH RECURSIVE ids(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM ids WHERE n < 10000)
        INSERT INTO agents_instructions SELECT 'old-'||n,'a',10+n,'accepted',1,'h','{}' FROM ids;
    ").expect("instructions");
    owned
}

fn rows(db: &Connection) -> String {
    db.query_row("SELECT group_concat(line) FROM (SELECT json_array(id,chat,place,state,version,hash,body) AS line FROM agents_instructions ORDER BY id)", [], |r| r.get(0)).expect("snapshot")
}

#[test]
fn queue_upgrade_keeps_a_restorable_copy_and_refuses_older_writers() {
    let owned = previous();
    let before = rows(&owned.connect());
    for _ in 0..2 {
        let db = owned.upgrade();
        assert_eq!(count(&db, AGENTS_VERSION), CURRENT_VERSION);
        assert_eq!(rows(&db), before);
        let plan = db
            .query_row(
                &format!("EXPLAIN QUERY PLAN {}", chats::QUEUE_COUNTS),
                ["a"],
                |r| r.get::<_, String>(3),
            )
            .expect("plan");
        assert!(
            plan.contains("COVERING INDEX agents_instructions_pending"),
            "{plan}"
        );
        for sql in [
            chats::UNFINISHED,
            chats::SENDING,
            chats::WITHDRAW,
            chats::PARENT_QUEUED,
            chats::FIRST_SENDING,
        ] {
            let mut statement = db
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .expect("prepare");
            let detail = statement
                .query_map(["a"], |row| row.get::<_, String>(3))
                .expect("query")
                .collect::<rusqlite::Result<Vec<_>>>()
                .expect("steps")
                .join("\n");
            assert!(
                detail.contains("agents_instructions_pending"),
                "{sql}\n{detail}"
            );
            assert!(!detail.contains("USE TEMP B-TREE"), "{sql}\n{detail}");
        }
        let instructions = chats::unfinished(&db, "a").expect("pending");
        assert_eq!(
            instructions
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            ["u", "q", "s", "r"]
        );
        assert!(chats::sending(&db, "a").expect("sending"));
        assert!(!chats::sending(&db, "b").expect("queued"));
        assert_eq!(
            db.query_row(chats::QUEUE_COUNTS, ["a"], |r| Ok((
                r.get::<_, u32>(0)?,
                r.get::<_, bool>(1)?
            )))
            .expect("queue"),
            (1, true)
        );
    }
    let old = owned
        .open(&crate::MIGRATIONS[..7])
        .err()
        .expect("must refuse");
    assert!(old.to_string().contains("newer than supported"));
    let copy = Connection::open(owned.backups().join("devbox-pre-test.db")).expect("backup");
    assert_eq!(count(&copy, AGENTS_VERSION), 7);
    assert_eq!(rows(&copy), before);
}

#[test]
fn failed_queue_upgrade_rolls_back_the_index_and_can_start_again() {
    let owned = previous();
    let before = rows(&owned.connect());
    let mut broken = crate::MIGRATIONS.to_vec();
    broken[7].sql =
        Box::leak(format!("{} INSERT INTO missing VALUES (1);", broken[7].sql).into_boxed_str());
    assert!(owned.open(&broken).is_err());
    let db = owned.connect();
    assert_eq!(count(&db, AGENTS_VERSION), 7);
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM sqlite_master WHERE name='agents_instructions_pending'"
        ),
        0
    );
    assert_eq!(rows(&db), before);
    drop(db);
    assert_eq!(rows(&owned.upgrade()), before);
}

#[test]
fn workflow_upgrade_keeps_the_queue_and_does_not_fabricate_v8_receipts() {
    let owned = previous();
    owned.open(&crate::MIGRATIONS[..8]).expect("schema 8");
    let before = rows(&owned.connect());
    for _ in 0..2 {
        let db = owned.upgrade();
        assert_eq!(rows(&db), before);
        assert_eq!(
            count(&db, "SELECT count(*) FROM agents_workflow_receipts"),
            0
        );
        assert_eq!(count(&db, "SELECT count(*) FROM agents_replay_turns"), 0);
        assert_eq!(
            count(&db, "SELECT count(*) FROM pragma_foreign_key_check"),
            0
        );
    }
}
