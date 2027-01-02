//! Schema 6, over a database a build of schema 5 wrote.
use super::*;
use crate::chat::model::StoredItem;
use devbox_harness::model::ChatItemBody;

fn schema_five() -> &'static [Migration] {
    &crate::MIGRATIONS[..5]
}

/// Every column the version before wrote, of every row, as SQLite quotes it.
fn rows(db: &Connection) -> Vec<String> {
    [
        "SELECT quote(rowid)||quote(id)||quote(project_id)||quote(state)||quote(updated_ms)||quote(closed_ms)||quote(body)||quote(request_id)||quote(request_hash) FROM agents_tasks ORDER BY rowid",
        "SELECT quote(id)||quote(generation)||quote(applied_seq)||quote(change)||quote(body)||quote(adapter) FROM agents_chats ORDER BY id",
        "SELECT quote(rowid)||quote(chat)||quote(position)||quote(key)||quote(change)||quote(kind)||quote(open)||quote(body) FROM agents_items ORDER BY chat,position",
    ]
    .iter()
    .flat_map(|sql| {
        db.prepare(sql)
            .expect("query")
            .query_map([], |row| row.get::<_, String>(0))
            .expect("rows")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("columns")
    })
    .collect()
}

fn files() -> ChatItemBody {
    ChatItemBody::Files {
        files: vec![],
        more: 0,
        status: Default::default(),
    }
}

fn stored(turn: Option<&str>, item: ChatItemBody) -> (&'static str, String) {
    let stored = StoredItem {
        tail: None,
        own: false,
        by_parent: false,
        at_ms: 1,
        generation: 1,
        turn: turn.map(Into::into),
        part: 0,
        item,
    };
    let body = serde_json::to_string(&stored).expect("item");
    (stored.item.kind(), body)
}

/// Two conversations of 100 items each. The last item of the second has a broken body of a kind
/// that the new index reads.
fn conversations(db: &Connection) {
    let db = db.unchecked_transaction().expect("load transaction");
    for chat in ["one", "two"] {
        db.execute(
            "INSERT INTO agents_tasks(id,project_id,state,updated_ms,body,request_id,request_hash) VALUES(?1,NULL,'idle',1,'{}',?1,'hash')",
            [chat],
        )
        .expect("task");
        db.execute(
            "INSERT INTO agents_chats(id,generation,applied_seq,change,body) VALUES(?1,1,0,100,'{}')",
            [chat],
        )
        .expect("chat");
        for position in 1..=100 {
            let turn = format!("t{}", position % 7);
            let (kind, mut body) = match position {
                1 => stored(Some("t1"), files()),
                2 => stored(None, files()),
                _ => stored(
                    Some(&turn),
                    ChatItemBody::Answer {
                        text: "답".into(),
                        questions: vec![],
                    },
                ),
            };
            let kind = if chat == "two" && position == 100 {
                body = r#"{"turn":"t1","#.into();
                "command"
            } else {
                kind
            };
            db.execute(
                "INSERT INTO agents_items(chat,position,key,change,kind,open,body) VALUES(?1,?2,?3,?2,?4,0,?5)",
                params![chat, position, format!("k{position}"), kind, body],
            )
            .expect("item");
        }
    }
    db.commit().expect("load commit");
}

fn turn_of(db: &Connection, chat: &str, position: u32) -> Option<String> {
    db.query_row(
        "SELECT turn FROM agents_items WHERE chat=?1 AND position=?2",
        params![chat, position],
        |row| row.get(0),
    )
    .expect("turn")
}

#[test]
fn the_sixth_schema_keeps_every_row() {
    let owned = OwnedDb {
        root: tempfile::tempdir().expect("owned folder"),
    };
    owned.open(schema_five()).expect("schema 5");
    conversations(&owned.connect());
    let before = rows(&owned.connect());
    assert_eq!(before.len(), 2 + 2 + 200);

    let db = owned.upgrade();
    assert_eq!(rows(&db), before);
    assert_eq!(turn_of(&db, "one", 1).as_deref(), Some("t1"));
    assert_eq!(turn_of(&db, "one", 2), None);
    assert_eq!(turn_of(&db, "one", 3).as_deref(), Some("t3"));
    assert_eq!(turn_of(&db, "two", 100), None);
    assert_eq!(count(&db, AGENTS_VERSION), CURRENT_VERSION);
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM sqlite_master WHERE name IN ('agents_items_turn','agents_items_any_turn','agents_items_latest','agents_items_report_position','agents_presets','agents_deleted','agents_deleted_project','agents_images','agents_images_chat','agents_images_upkeep','agents_keep')"
        ),
        11
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM pragma_table_info('agents_deleted') WHERE name IN ('id','request_id','project_id','branch','worktree_path','directory','deleted_ms')"
        ),
        7
    );
    assert_eq!(
        count(&db, "SELECT count(*) FROM pragma_foreign_key_check"),
        0
    );

    drop(db);
    let db = owned.upgrade();
    assert_eq!(rows(&db), before);
    assert_eq!(count(&db, AGENTS_VERSION), CURRENT_VERSION);
}

#[test]
fn a_daemon_that_knows_schema_five_refuses_schema_six() {
    let owned = OwnedDb {
        root: tempfile::tempdir().expect("owned folder"),
    };
    drop(owned.upgrade());
    let refused = owned.open(schema_five()).err().expect("refused");
    assert!(
        refused.to_string().contains("newer than supported"),
        "{refused}"
    );
}

#[test]
fn a_turn_is_found_by_the_index() {
    let owned = OwnedDb {
        root: tempfile::tempdir().expect("owned folder"),
    };
    let db = owned.upgrade();
    let plan: Vec<String> = db
        .prepare(
            "EXPLAIN QUERY PLAN SELECT body FROM agents_items WHERE chat=?1 AND turn=?2 AND kind IN ('files','command') ORDER BY position",
        )
        .expect("plan")
        .query_map(["one", "t1"], |row| row.get(3))
        .expect("rows")
        .collect::<rusqlite::Result<_>>()
        .expect("columns");
    assert!(
        plan.iter().any(|line| line.contains("agents_items_turn")),
        "{plan:?}"
    );
}

#[test]
#[ignore = "measure the migration on 1,000 conversations"]
fn measure_schema_six() {
    let owned = OwnedDb {
        root: tempfile::tempdir().expect("owned folder"),
    };
    owned.open(schema_five()).expect("schema 5");
    let db = owned.connect();
    db.execute_batch("
        BEGIN;
        WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<1000)
        INSERT INTO agents_tasks(id,project_id,state,updated_ms,body,request_id,request_hash)
        SELECT i,NULL,'closed',1,'{}',i,'hash' FROM n;
        INSERT INTO agents_chats(id,generation,applied_seq,change,body)
        SELECT id,1,0,30,'{}' FROM agents_tasks;
        WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<30),
        items AS (SELECT i, CASE i%5 WHEN 1 THEN 'user' WHEN 2 THEN 'command' WHEN 3 THEN 'files' ELSE 'answer' END AS kind FROM n)
        INSERT INTO agents_items(chat,position,key,change,kind,open,body)
        SELECT id,i,i,i,kind,0,json_object('turn','t'||((i-1)/5),'atMs',i,'item',
          json_object('kind',kind,'text',printf('%01024d',i))) FROM agents_chats CROSS JOIN items;
        COMMIT;").expect("large fixture");
    drop(db);
    let start = std::time::Instant::now();
    let db = owned.upgrade();
    println!("schema 6 upgrade including backup: {:?}", start.elapsed());
    assert_eq!(count(&db, "SELECT count(*) FROM agents_items"), 30000);
}

#[test]
fn growing_text_gets_its_turn_only_when_closed() {
    let owned = OwnedDb {
        root: tempfile::tempdir().expect("owned folder"),
    };
    let db = owned.upgrade();
    conversations(&db);
    for kind in [
        "answer",
        "thinking",
        "plan",
        "command",
        "tool",
        "preparation",
        "files",
        "user",
    ] {
        db.execute(
            "UPDATE agents_items SET kind=?1, open=1 WHERE chat='one' AND position=3",
            [kind],
        )
        .expect("open");
        let grows = !matches!(kind, "files" | "user");
        assert_eq!(
            turn_of(&db, "one", 3).as_deref(),
            (!grows).then_some("t3"),
            "{kind}"
        );
        db.execute(
            "UPDATE agents_items SET open=0 WHERE chat='one' AND position=3",
            [],
        )
        .expect("close");
        assert_eq!(turn_of(&db, "one", 3).as_deref(), Some("t3"), "{kind}");
    }
}
