//! One thousand closed conversations in the live daemon. Times are observations only.
mod support;

use devbox_cli::client::Client;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use support::chat::*;

async fn ready(chat: &mut Chat) -> (Client, Duration) {
    let since = Instant::now();
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    call(&client, "agents.history", json!({"text":"","limit":1})).await;
    (client, since.elapsed())
}

async fn all(client: &Client) -> Vec<String> {
    let mut ids = vec![];
    let mut cursor = Value::Null;
    let since = Instant::now();
    loop {
        let request = json!({"text":"기록","cursor":cursor});
        let page = call(client, "agents.history", request).await;
        if page["filling"] == true {
            assert!(ids.is_empty());
            assert!(since.elapsed() < Duration::from_secs(120), "still filling");
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        }
        let items = page["items"].as_array().expect("history");
        for item in items {
            assert_eq!(item["found"]["part"], "answer");
            ids.push(item["id"].as_str().expect("ID").to_owned());
        }
        cursor = page["next"].clone();
        if cursor.is_null() {
            return ids;
        }
        assert!(!items.is_empty() && ids.len() <= 1000);
    }
}

fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970")
        .as_secs_f64()
        * 1000.0
}

// Measure at the actual SQLite update. A client can miss live notifications during a busy write.
async fn while_streaming(chat: &Chat, client: &Client, ids: &[String]) -> String {
    const BASELINE: usize = 25;
    const PIECES: usize = 600;
    chat.execute(
        "CREATE TABLE writes(at REAL, added TEXT);
         CREATE TRIGGER stored AFTER UPDATE OF body ON agents_items WHEN new.kind='answer'
         BEGIN
           INSERT INTO writes VALUES(unixepoch('subsec')*1000,
             substr(json_extract(new.body,'$.item.text'),length(json_extract(old.body,'$.item.text'))+1));
         END;",
    ).await;
    let gate = chat.daemon.home.path().join("stream");
    let body = json!({"kind":"answer","text":"","questions":[]});
    let mut actions = vec![
        accepted(),
        turn_started(),
        event(
            "item",
            json!({"key":"a","turn":"$turn","open":true,"body":body}),
        ),
    ];
    for n in 0..PIECES {
        if n == BASELINE {
            actions.push(json!({"waitFor":gate}));
        }
        actions.push(event("append", json!({"key":"a","text":"$now "})));
        actions.push(json!({"sleep":20}));
    }
    actions.push(event("closed", json!({"key":"a","status":"done"})));
    actions.push(turn_ended());
    chat.write_script(on("instruct", actions));
    let id = chat.start(client, "go").await;
    items_when(client, &id, |items| {
        of_kind(items, "answer").iter().any(|answer| {
            answer["text"]
                .as_str()
                .expect("answer text")
                .split_whitespace()
                .count()
                == BASELINE
        })
    })
    .await;

    let start = now();
    std::fs::write(gate, "").expect("release the synthetic stream");
    for part in ids.chunks(200) {
        let answer = call(client, "agents.history_delete", json!({"ids":part})).await;
        assert_eq!(answer, json!({"deleted":part,"kept":[]}));
    }
    let end = now();
    state(client, &id, "idle").await;
    let mut pieces = vec![];
    for row in chat
        .query("SELECT json_array(at,added) FROM writes ORDER BY rowid")
        .await
    {
        let (at, added): (f64, String) =
            serde_json::from_str(&row).expect("time and appended text");
        for word in added.split_whitespace() {
            let sent = word.parse::<f64>().expect("timestamp from the tool");
            pieces.push((sent, at - sent));
        }
    }
    assert_eq!(pieces.len(), PIECES);
    let worst = |from, to| {
        pieces
            .iter()
            .filter(|(at, _)| *at >= from && *at < to)
            .map(|(_, delay)| *delay)
            .reduce(f64::max)
            .expect("pieces during this phase")
    };
    eprintln!(
        "delete {:.1} ms; max time to SQLite update: before {:.1} ms, during {:.1} ms",
        end - start,
        worst(0.0, start),
        worst(start, end)
    );
    id
}

async fn index_counts(chat: &Chat) -> [i64; 3] {
    let index = devbox_core::IndexDb::open(&chat.daemon.paths.index_db_path).expect("owned index");
    index
        .read(|tx| {
            let count = |table| {
                tx.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
            };
            Ok([
                count("history_tasks")?,
                count("history_rows")?,
                count("history_fts")?,
            ])
        })
        .await
        .expect("index counts")
}

#[tokio::test]
async fn a_thousand_conversations_are_found_and_deleted_while_an_answer_comes() {
    let mut chat = Chat::new();
    // Migrate before either timing. A socket can accept a connection before the daemon is ready.
    assert!(chat.query("SELECT id FROM agents_tasks").await.is_empty());
    let (client, empty) = ready(&mut chat).await;
    assert!(all(&client).await.is_empty());
    drop(client);
    chat.daemon.stop();

    let ids: Vec<_> = (1..=1000).rev().map(|n| format!("a{n:032}")).collect();
    chat.execute(include_str!("support/history_scale.sql"))
        .await;
    let folders = chat.daemon.paths.data_dir.join("agents");
    for id in &ids {
        let folder = folders.join(id).join("images");
        std::fs::create_dir_all(&folder).expect("owned image folder");
        std::fs::write(folder.join("fixture"), b"owned").expect("owned file");
    }
    let (client, full) = ready(&mut chat).await;
    eprintln!("time to first reply: empty {empty:?}, full {full:?}");
    let found = all(&client).await;
    assert_eq!(found.len(), 1000);
    assert_eq!(found, ids);
    assert_eq!(index_counts(&chat).await, [1000, 31000, 31000]);

    let live = while_streaming(&chat, &client, &ids).await;
    assert!(all(&client).await.is_empty());
    assert_eq!(index_counts(&chat).await, [0; 3]);
    for column in [
        "id FROM agents_tasks",
        "id FROM agents_chats",
        "chat FROM agents_items",
    ] {
        assert_eq!(
            chat.query(&format!("SELECT DISTINCT {column}")).await,
            std::slice::from_ref(&live)
        );
    }
    assert_eq!(
        chat.query("SELECT id FROM agents_deleted ORDER BY id DESC")
            .await,
        ids
    );
    for id in ids {
        assert!(!folders.join(id).try_exists().expect("check deleted folder"));
    }
}
