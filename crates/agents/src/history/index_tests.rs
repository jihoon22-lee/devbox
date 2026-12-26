use super::doc::BATCH_ROWS;
use super::index::codes;
use super::test_fixture::*;
use super::*;
use crate::chat::test_fixture::answer;
use devbox_core::HubMessage;
use std::time::Duration;

/// A conversation of three batches: the title, one instruction and 1,200 answers.
async fn long(past: &Past, id: &str, title: &str, closed_ms: i64) {
    let mut items = vec![user("긴 일을 부탁")];
    items.extend((0..1200).map(|n| answer(&format!("답 number{n}"))));
    put(&past.db, closed(id, title, closed_ms), Some(items)).await;
}
const LONG: (i64, i64) = (1202, 1202);

#[tokio::test]
async fn one_broken_row_stops_nothing() {
    let mut past = Past::new();
    for (id, at) in [("one", 1), ("two", 4)] {
        let said = vec![user("부탁"), answer("온전한 말")];
        put(&past.db, closed(id, "제목", at), Some(said)).await;
    }
    past.db
        .write(|tx| {
            // Not JSON, not a task, and not text.
            for (id, at, body) in [
                ("x", 2, "'{\"title\":'"),
                ("y", 3, "'{\"title\":\"온전한 말\"}'"),
                ("z", 5, "CAST(X'7b22ff' AS TEXT)"),
            ] {
                tx.execute(
                    &format!("INSERT INTO agents_tasks(id,state,updated_ms,closed_ms,body) VALUES('{id}','closed',0,{at},{body})"),
                    [],
                )?;
            }
            // And one item in a whole conversation.
            tx.execute("UPDATE agents_items SET body='{' WHERE chat='two' AND kind='user'", [])
        })
        .await
        .expect("broken rows");
    past.start();
    past.filled().await;
    assert_eq!(ids(&past.find("온전한").await), ["two", "one"]);
    assert_eq!(ids(&past.find("").await), ["two", "one"]);

    past.kill().await;
    let hold = past.start();
    past.filled().await;
    assert_eq!(hold.count(), 0, "nothing is put in again");
    assert_eq!(ids(&past.find("온전한").await), ["two", "one"]);
}

#[tokio::test]
async fn a_long_conversation_is_written_in_pieces() {
    let mut past = Past::new();
    long(&past, "rows", "많은 줄", 1).await;
    let hold = past.start();
    past.filled().await;
    assert_eq!(hold.count(), 3);
    assert_eq!(past.rows("rows").await, LONG);

    let large = "글자 ".repeat(1024 * 1024 / 7);
    let items = (0..5).map(|_| answer(&large)).collect();
    put(&past.db, closed("bytes", "큰 글", 2), Some(items)).await;
    past.told("bytes");
    assert!(past.index().caught_up(Duration::from_secs(30)).await);
    assert_eq!(past.find("큰").await.items.len(), 1);
    assert_eq!(hold.count(), 5, "three of the large answers, then two");
}

#[tokio::test]
async fn a_v105_task_is_found_by_its_follow_up() {
    let root = tempfile::tempdir().expect("owned folder");
    let db = open(&root, &crate::MIGRATIONS[..5]);
    db.write(|tx| {
        let body = r#"{"id":"old","projectId":"p","title":"옛 작업","profile":"claude","baseBranch":null,"branch":null,"worktreePath":null,"workdir":"/owned","sessionId":null,"terminalId":null,"state":"closed","reason":null,"attention":null,"port":20000,"prompt":"처음 말","followUps":[{"atMs":1,"text":"둘째 말"},{"atMs":2,"text":"나중에 덧붙인 말"}],"tokens":null,"prUrl":null,"closedHow":"merged","createdMs":0,"updatedMs":5,"closedMs":5,"location":"project"}"#;
        tx.execute(
            "INSERT INTO agents_tasks(id,project_id,state,updated_ms,closed_ms,body) VALUES('old','p','closed',5,5,?1)",
            [body],
        )
    })
    .await
    .expect("old row");
    drop(db);

    let mut past = Past::over(root);
    past.start();
    past.filled().await;
    let entry = past.only("덧붙인").await;
    assert_eq!((entry.id.as_str(), entry.closed_ms), ("old", 5));
    let found = entry.found.expect("found");
    assert_eq!(found.part, HistoryPart::Instruction);
    assert_eq!(found.text, "나중에 덧붙인 말");
    assert_eq!(found.position, None);
    let found = past.only("처음").await.found.expect("found");
    assert_eq!(found.part, HistoryPart::Instruction);
}

#[tokio::test]
async fn a_lost_index_is_filled_again() {
    async fn results(past: &Past) -> Vec<Vec<HistoryEntry>> {
        let mut results = vec![];
        for text in ["답", "number1199", "부탁", "제목", "다른"] {
            let page = past.find(text).await;
            assert!(!page.filling, "{text}");
            results.push(page.items);
        }
        results
    }
    let mut past = Past::new();
    // The last closed is filled first.
    long(&past, "long", "긴 제목", 9).await;
    put(&past.db, terminal("cli", "다른 제목", 3), None).await;
    past.start();
    past.filled().await;
    let before = results(&past).await;
    let found: Vec<usize> = before.iter().map(Vec::len).collect();
    assert_eq!(found, [1, 1, 1, 2, 1]);

    for cut_off in [false, true] {
        past.kill().await;
        for name in ["index.db", "index.db-wal", "index.db-shm"] {
            let removed = std::fs::remove_file(past.file(name));
            assert!(removed.is_ok() || name != "index.db", "{removed:?}");
        }
        let mut hold = past.start();
        hold.after(if cut_off { 2 } else { 0 });
        hold.held().await;
        let list = past.find("").await;
        assert!(list.filling);
        assert_eq!(ids(&list), ["long", "cli"]);
        if cut_off {
            assert_eq!(past.rows("long").await, (1000, 1000));
            past.kill().await;
            hold = past.start();
        }
        hold.open();
        past.filled().await;
        assert_eq!(results(&past).await, before);
        assert_eq!(past.rows("long").await, LONG);
    }
}

#[tokio::test]
async fn a_task_removed_while_indexed_leaves_no_row() {
    for killed in [false, true] {
        let mut past = Past::new();
        long(&past, "gone", "사라질 일", 2).await;
        put(&past.db, closed("kept", "남을 일", 1), Some(vec![])).await;
        let mut hold = past.start();
        hold.after(1);
        hold.held().await;
        assert_eq!(past.rows("gone").await.0, 500);
        past.remove("gone").await;
        if killed {
            past.kill().await;
            hold = past.start();
        }
        hold.open();
        past.filled().await;
        assert_eq!(past.rows("gone").await.0, 0);
        assert_eq!(past.count("SELECT count(*) FROM history_tasks").await, 1);
        assert!(past.find("number7").await.items.is_empty());
        past.only("남을").await;
    }
    // Between the reading of its last texts and their writing.
    let mut past = Past::new();
    put(&past.db, closed("gone", "사라질 일", 2), Some(vec![])).await;
    let hold = past.start();
    hold.after(0);
    hold.held().await;
    past.remove("gone").await;
    hold.open();
    past.filled().await;
    assert_eq!(past.count("SELECT count(*) FROM history_rows").await, 0);
    assert_eq!(past.count("SELECT count(*) FROM history_tasks").await, 0);
}

#[tokio::test]
async fn a_removed_task_is_taken_out_when_asked() {
    let mut past = Past::new();
    long(&past, "gone", "사라질 일", 2).await;
    put(&past.db, closed("kept", "남을 일", 1), Some(vec![])).await;
    past.start();
    past.filled().await;
    past.remove("gone").await;
    let asked = ["gone".to_owned(), "never".to_owned()];
    past.index().look_again(&asked).await.expect("look again");
    assert_eq!(past.rows("gone").await.0, 0);
    assert_eq!(past.count("SELECT count(*) FROM history_tasks").await, 1);
    past.only("남을").await;
}

/// It is indexed anew: its old texts go, and before the new ones come it is deleted.
#[tokio::test]
async fn a_task_removed_between_two_versions_is_tidied_too() {
    let mut past = Past::new();
    // With its title these are the rows of one whole batch.
    let texts = (1..BATCH_ROWS).map(|n| user(&format!("text {n}")));
    put(&past.db, closed("a", "이름", 1), Some(texts.collect())).await;
    let hold = past.start();
    past.filled().await;
    assert_eq!(past.rows("a").await.0, BATCH_ROWS as i64);
    let renamed = closed("a", "새이름", 1);
    let written = past.db.write(move |tx| crate::store::put(tx, &renamed));
    written.await.expect("rename");
    hold.after(0);
    past.told("a");
    hold.held().await;
    // The write that is held takes one whole batch out. The next look finds no task.
    past.remove("a").await;
    hold.open();
    assert!(past.index().caught_up(Duration::from_secs(30)).await);
    assert_eq!(past.count("SELECT count(*) FROM history_tasks").await, 0);
    let due = "SELECT ifnull(sum(due),0) FROM history_upkeep";
    assert_eq!(past.count(due).await, 1);
}

#[tokio::test]
async fn a_task_renamed_while_indexed_is_there_once() {
    let mut past = Past::new();
    long(&past, "a", "옛이름", 1).await;
    let rename = async |past: &Past, title: &str| {
        let task = closed("a", title, 1);
        let written = past.db.write(move |tx| crate::store::put(tx, &task));
        written.await.expect("rename");
    };
    let hold = past.start();
    hold.after(1);
    hold.held().await;
    rename(&past, "새이름").await;
    past.told("a");
    hold.open();
    past.filled().await;
    assert_eq!(past.rows("a").await, LONG);
    past.only("새이름").await;
    assert!(past.find("옛이름").await.items.is_empty());

    // Killed before it was told: the next start sees that the title is not the one that is in.
    past.kill().await;
    std::fs::remove_file(past.file("index.db")).expect("owned index");
    let _ = std::fs::remove_file(past.file("index.db-wal"));
    let _ = std::fs::remove_file(past.file("index.db-shm"));
    let hold = past.start();
    hold.after(1);
    hold.held().await;
    rename(&past, "끝이름").await;
    hold.open();
    past.filled().await;
    past.kill().await;
    past.start();
    past.filled().await;
    past.only("끝이름").await;
    assert_eq!(past.rows("a").await, LONG);
}

#[tokio::test]
async fn a_lagging_subscription_misses_nothing() {
    let mut past = Past::new();
    past.start();
    past.filled().await;
    put(&past.db, closed("late", "놓친 일", 1), Some(vec![])).await;
    past.told("late");
    // The index does not run in between, so the first of them is lost with the others.
    let mut other = past.hub.subscribe("agents.changed");
    for _ in 0..=devbox_core::hub::QUEUE {
        past.told("nobody");
    }
    assert_eq!(other.recv().await, Some(HubMessage::Resync));
    let page = past.find("놓친").await;
    assert_eq!(ids(&page), ["late"]);
    assert!(!page.filling);
}

async fn sql(past: &Past, sql: &'static str) {
    let index = &past.index().db;
    let written = index.write(move |tx| tx.execute_batch(sql));
    written.await.expect("sql");
}

#[tokio::test]
async fn a_failed_write_is_tried_again() {
    let mut past = Past::new();
    past.start();
    past.filled().await;
    sql(
        &past,
        "CREATE TRIGGER refuse BEFORE INSERT ON history_rows BEGIN SELECT RAISE(ABORT,'no'); END;",
    )
    .await;
    put(&past.db, closed("a", "다시 할 일", 1), Some(vec![])).await;
    past.told("a");
    let page = past.find("다시").await;
    assert!(page.items.is_empty());
    assert!(page.filling);
    sql(&past, "DROP TRIGGER refuse;").await;
    past.filled().await;
    past.only("다시").await;
}

/// Its first batch goes in every time.
#[tokio::test]
async fn the_pauses_grow_when_a_later_batch_fails() {
    let mut past = Past::new();
    long(&past, "a", "긴 일", 1).await;
    let hold = past.start();
    sql(&past, "CREATE TRIGGER refuse BEFORE INSERT ON history_rows WHEN NEW.position=700 BEGIN SELECT RAISE(ABORT,'no'); END;").await;
    let done = async |past: &Past| assert!(past.index().caught_up(Duration::from_secs(30)).await);
    for tries in 1..=5 {
        // The texts of the first batch and the refused ones. From the second try on, what the
        // last one brought goes before them.
        let batches = 3 * tries - 1;
        soon(async {
            while hold.count() < batches {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
        done(&past).await;
        assert_eq!(hold.count(), batches);
        // More than the first four pauses: 1, 2, 5 and 10 s.
        pass(Duration::from_secs(15)).await;
    }
    // The fifth is 30 s. Between two answers the index does what is due.
    done(&past).await;
    done(&past).await;
    assert_eq!(hold.count(), 14);
}

/// Otherwise the next first page would be read again for each batch that goes.
#[tokio::test]
async fn old_texts_go_before_the_next_are_read() {
    let mut past = Past::new();
    long(&past, "a", "옛이름", 1).await;
    past.start();
    past.filled().await;
    let write = async |sql: &'static str| {
        let written = past.db.write(move |tx| tx.execute_batch(sql));
        written.await.expect("sql");
    };
    write("UPDATE agents_tasks SET body=replace(body,'옛이름','새이름'); ALTER TABLE agents_items RENAME TO away;").await;
    let look = past.index().look_again(&["a".to_owned()]).await;
    assert!(look.is_err(), "the texts cannot be read");
    // Two whole batches are gone. The rest goes in the write that brings the next texts.
    assert_eq!(past.rows("a").await, (202, 202));
    write("ALTER TABLE away RENAME TO agents_items;").await;
    pass(Duration::from_secs(2)).await;
    past.filled().await;
    assert_eq!(past.rows("a").await, LONG);
    past.only("새이름").await;
}

/// The log says no more of a failure than these.
#[tokio::test]
async fn a_failure_is_told_by_its_numbers() {
    let mut past = Past::new();
    past.start();
    let index = &past.index().db;
    let refused = index.write(|tx| {
        tx.execute_batch("CREATE TEMP TRIGGER refuse BEFORE INSERT ON history_rows BEGIN SELECT RAISE(ABORT,'no'); END; INSERT INTO history_rows(task,part,position) VALUES('a',0,0);")
    });
    let refused = refused.await.expect_err("refused");
    assert_eq!(codes(&refused), (Some(19), Some(1811)));
    let no_words = index.read(|tx| {
        let sql = "SELECT count(*) FROM history_fts WHERE history_fts MATCH '\"'";
        tx.query_row(sql, [], |row| row.get::<_, i64>(0))
    });
    let no_words = no_words.await.expect_err("not a query");
    assert_eq!(codes(&no_words), (Some(1), Some(1)));
    assert_eq!(codes(&devbox_core::CoreError::DbClosed), (None, None));
}
