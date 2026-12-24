//! Deleting past tasks with a real daemon: when it ends in the middle, for the other windows and
//! in the support bundle.

mod support;

use devbox_cli::client::Client;
use devbox_core::IndexDb;
use devbox_protocol::{
    message::ClientKind,
    secrets::{Bootstrap, Unlock},
};
use devbox_secrets::crypto::Key;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Instant,
};
use support::chat::*;

/// In every answer of the scripted tool here.
const WORD: &str = "숨은참새둥지";

fn answers(chat: &Chat) {
    let answer = json!({"key":"$turn-answer","turn":"$turn","open":false,
        "body":{"kind":"answer","text":format!("숲에 {WORD}가 있습니다."),"questions":[]}});
    let actions = vec![
        accepted(),
        turn_started(),
        event("item", answer),
        turn_ended(),
    ];
    chat.write_script(on("instruct", actions));
}

/// A conversation with one answer, closed by the user.
async fn past(chat: &Chat, client: &Client, prompt: &str) -> String {
    let id = chat.start(client, prompt).await;
    items_when(client, &id, |items| !of_kind(items, "answer").is_empty()).await;
    state(client, &id, "idle").await;
    ends(client, "agents.close", &id, false).await;
    state(client, &id, "closed").await;
    id
}

async fn found(client: &Client) -> Vec<String> {
    let page = call(client, "agents.history", json!({"text":"참새"})).await;
    let items = page["items"].as_array().expect("items").iter();
    items
        .map(|item| item["id"].as_str().expect("ID").to_owned())
        .collect()
}

fn folder(chat: &Chat, id: &str) -> PathBuf {
    chat.daemon.paths.data_dir.join("agents").join(id)
}

/// How many rows the index has of the task: of its texts, and of itself.
async fn indexed(chat: &Chat, id: &str) -> (i64, i64) {
    let index = IndexDb::open(&chat.daemon.paths.index_db_path).expect("owned index");
    let id = id.to_owned();
    let read = index.read(move |tx| {
        let count = |sql: &str| tx.query_row(sql, [&id], |row| row.get(0));
        Ok((
            count("SELECT count(*) FROM history_rows WHERE task=?1")?,
            count("SELECT count(*) FROM history_tasks WHERE task=?1")?,
        ))
    });
    read.await.expect("rows")
}

async fn indexed_when(chat: &Chat, id: &str, ready: impl Fn((i64, i64)) -> bool) {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let rows = indexed(chat, id).await;
        if ready(rows) {
            return;
        }
        assert!(Instant::now() < deadline, "not in time: {rows:?}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// Every row of `devbox.db` that belongs to the task.
async fn rows(chat: &Chat, id: &str) -> Vec<String> {
    let mut rows = vec![];
    for sql in [
        "SELECT body||ifnull(request_id,'') FROM agents_tasks WHERE id='ID'",
        "SELECT body FROM agents_runtime WHERE id='ID'",
        "SELECT change||body FROM agents_chats WHERE id='ID'",
        "SELECT position||key||change||body FROM agents_items WHERE chat='ID' ORDER BY position",
        "SELECT id||body FROM agents_instructions WHERE chat='ID' ORDER BY place",
    ] {
        rows.extend(chat.query(&sql.replace("ID", id)).await);
    }
    rows
}

/// The files of the task's own folder.
fn files(chat: &Chat, id: &str) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(folder(chat, id))
        .expect("own folder")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.is_file())
        .map(|path| (path.clone(), std::fs::read(&path).expect("file")))
        .collect();
    files.sort();
    files
}

fn delete(ids: &[String]) -> Value {
    json!({ "ids": ids })
}

#[tokio::test]
async fn a_crash_while_deleting_finishes_later() {
    let mut chat = Chat::faulted("delete.second");
    answers(&chat);
    let client = chat.daemon.client().await;
    let mut ids = vec![];
    for prompt in ["하나", "둘", "셋"] {
        ids.push(past(&chat, &client, prompt).await);
    }
    for id in &ids {
        indexed_when(&chat, id, |(texts, task)| texts > 0 && task == 1).await;
        std::fs::write(folder(&chat, id).join("run.sh"), id).expect("own file");
    }
    let third = (rows(&chat, &ids[2]).await, files(&chat, &ids[2]));
    assert!(third.0.len() >= 5 && third.1.len() == 1, "{third:?}");
    let lost = client
        .raw_call("agents.history_delete", delete(&ids), None)
        .await;
    assert!(lost.is_err(), "{lost:?}");
    drop(client);
    chat.dies().await;
    // It ended after the second was deleted and before its folder and its words were gone.
    assert_eq!(
        chat.query("SELECT id FROM agents_tasks").await,
        [ids[2].clone()]
    );
    assert!(!folder(&chat, &ids[0]).exists());
    assert!(folder(&chat, &ids[1]).is_dir());
    assert_eq!(indexed(&chat, &ids[0]).await, (0, 0));
    assert!(indexed(&chat, &ids[1]).await.0 > 0);

    chat.relaunch();
    let client = chat.daemon.client().await;
    let second = folder(&chat, &ids[1]);
    until("its folder goes", || !second.exists()).await;
    indexed_when(&chat, &ids[1], |rows| rows == (0, 0)).await;
    assert_eq!(rows(&chat, &ids[1]).await, Vec::<String>::new());
    assert_eq!((rows(&chat, &ids[2]).await, files(&chat, &ids[2])), third);
    assert_eq!(found(&client).await, [ids[2].clone()]);

    let answer = call(&client, "agents.history_delete", delete(&ids)).await;
    assert_eq!(answer, json!({"deleted":ids,"kept":[]}));
    assert_eq!(
        chat.query("SELECT id FROM agents_tasks").await,
        Vec::<String>::new()
    );
    assert!(!folder(&chat, &ids[2]).exists());
    assert_eq!(found(&client).await, Vec::<String>::new());
    assert!(chat.folder.is_dir(), "the folder they worked in stays");
}

#[tokio::test]
async fn a_half_indexed_task_leaves_nothing() {
    let mut chat = Chat::launched();
    answers(&chat);
    let client = chat.daemon.client().await;
    let id = past(&chat, &client, "길게").await;
    drop(client);
    chat.daemon.stop();
    // Its answer 1,200 times more. The index has to take it anew, in three batches.
    let more = format!(
        "WITH RECURSIVE n(at) AS (SELECT 1 UNION ALL SELECT at+1 FROM n WHERE at<1200),
  c(change, position) AS (SELECT max(change), max(position) FROM agents_items WHERE chat='{id}')
INSERT INTO agents_items(chat,position,key,change,kind,open,body)
  SELECT i.chat,c.position+n.at,'more'||n.at,c.change+n.at,i.kind,0,i.body
  FROM n, c, agents_items i WHERE i.chat='{id}' AND i.kind='answer';
UPDATE agents_chats SET change=change+1200 WHERE id='{id}';"
    );
    chat.execute(&more).await;
    chat.daemon
        .extra_env
        .push(("DEVBOX_TEST_FAULT".into(), "delete.half_indexed".into()));
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    indexed_when(&chat, &id, |rows| rows == (500, 1)).await;
    let ids = [id.clone()];
    let lost = client
        .raw_call("agents.history_delete", delete(&ids), None)
        .await;
    assert!(lost.is_err(), "{lost:?}");
    drop(client);
    chat.dies().await;
    assert_eq!(rows(&chat, &id).await, Vec::<String>::new());
    assert_eq!(
        indexed(&chat, &id).await,
        (500, 1),
        "the index did not know"
    );

    chat.relaunch();
    let client = chat.daemon.client().await;
    indexed_when(&chat, &id, |rows| rows == (0, 0)).await;
    assert_eq!(found(&client).await, Vec::<String>::new());
    let own = folder(&chat, &id);
    until("its folder goes", || !own.exists()).await;
}

#[tokio::test]
async fn another_window_is_told() {
    let chat = Chat::launched();
    answers(&chat);
    let client = chat.daemon.client().await;
    let id = past(&chat, &client, "하나").await;
    let other = chat.daemon.client().await;
    let mut told = other
        .subscribe("agents.history_deleted")
        .await
        .expect("subscribe");
    let ids = [id.clone()];
    call(&client, "agents.history_delete", delete(&ids)).await;
    let event = tokio::time::timeout(PATIENCE, told.next_event()).await;
    let event = event.expect("told in time").expect("event");
    let event: Value = serde_json::from_str(&event.payload).expect("JSON");
    assert_eq!(event, json!({"ids":ids}));
    let (code, _) = refused(&other, "agents.get", json!({"id":id})).await;
    assert_eq!(code, "agents.not_found");
    // What it asks when it was not connected meanwhile.
    let asked = json!({"ids":[id, format!("a{}", "0".repeat(32))]});
    assert_eq!(
        call(&other, "agents.deleted", asked).await,
        json!({"ids":ids})
    );
}

fn contains(bytes: &[u8], text: &str) -> bool {
    bytes
        .windows(text.len())
        .any(|part| part == text.as_bytes())
}

/// The files below `folder` with `text` in them. No link is followed.
fn files_with(folder: &Path, text: &str) -> Vec<PathBuf> {
    let mut found = vec![];
    for entry in std::fs::read_dir(folder).expect("folder") {
        let entry = entry.expect("entry");
        let (path, kind) = (entry.path(), entry.file_type().expect("kind"));
        if kind.is_dir() {
            found.extend(files_with(&path, text));
        } else if kind.is_file() && std::fs::read(&path).is_ok_and(|bytes| contains(&bytes, text)) {
            found.push(path);
        }
    }
    found
}

/// The bundle is made from the data folder, which had the word.
#[tokio::test]
async fn a_support_bundle_does_not_hold_it() {
    let chat = Chat::launched();
    answers(&chat);
    let client = chat.daemon.client().await;
    let ids = [past(&chat, &client, &format!("{WORD}를 찾아 줘")).await];
    assert_eq!(found(&client).await, ids);
    let data = &chat.daemon.paths.data_dir;
    assert_ne!(files_with(data, WORD), Vec::<PathBuf>::new());
    call(&client, "agents.history_delete", delete(&ids)).await;
    // The bundle has the logs only while the secrets are open, to mask them.
    let app = Client::connect(&chat.daemon.socket, ClientKind::App, &chat.daemon.instance);
    let app = app.await.expect("app client");
    let bootstrap = Bootstrap {
        key_id: Key::from_bytes([7; 32]).id(),
        blob: b"synthetic-sealed-fixture".to_vec(),
    };
    let done = app.raw_call("secrets.bootstrap", &bootstrap, None).await;
    done.expect("fixture key");
    let unlock = Unlock { key: vec![7; 32] };
    let done = app.raw_call("secrets.unlock", &unlock, None).await;
    done.expect("open secrets");
    let bundle = call(&client, "tools.support_bundle", json!({})).await;
    assert_eq!(bundle["logsOmitted"], Value::Null, "{bundle}");
    let bundle = std::fs::read(bundle["path"].as_str().expect("path")).expect("bundle");
    // Its entries are stored as they are: what the log says can be read in the bytes.
    assert!(contains(&bundle, "logs/0.log") && contains(&bundle, "daemon ready"));
    assert!(!contains(&bundle, WORD));
}
