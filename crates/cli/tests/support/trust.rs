//! The question before a tool reads the settings files of its folder. The scripted tool looks for
//! `.synthetic/{config,rights}.json`.

use super::chat::*;
use devbox_cli::client::Client;
use serde_json::{Value, json};
use std::path::Path;

pub const CONFIG: &str = ".synthetic/config.json";
pub const RIGHTS: &str = ".synthetic/rights.json";

/// The scripted tool finds these files, or is told of them.
pub fn put(folder: &Path, file: &str) {
    let path = folder.join(file);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
    std::fs::write(path, "{}").expect("file");
}

/// What `method` asks about the folder's settings files.
pub async fn asked(client: &Client, method: &str, params: Value) -> Value {
    let (code, detail) = refused(client, method, params).await;
    assert_eq!(code, "agents.folder_trust", "{detail}");
    detail
}

/// The same request with an answer to `question`.
pub fn with(request: &Value, question: &Value, answer: &str) -> Value {
    let mut request = request.clone();
    request["trust"] = json!({"digest":question["digest"],"answer":answer});
    request
}

/// Starts a task whose folder is asked about first.
pub async fn start_with(client: &Client, request: &Value, answer: &str) -> String {
    let question = asked(client, "agents.start", request.clone()).await;
    start(client, with(request, &question, answer)).await
}

pub fn reopening(id: &str, generation: u32) -> Value {
    json!({"id":id,"generation":generation})
}

pub async fn off(client: &Client, id: &str) -> Value {
    task_when(client, id, |task| task["chat"]["process"] == "off").await
}

pub async fn on_again(client: &Client, id: &str, generation: u32) {
    task_when(client, id, |task| {
        task["chat"]["generation"] == generation && task["chat"]["process"] == "on"
    })
    .await;
}

/// The tool ends by itself after its first answer.
pub fn answers_and_leaves() -> Value {
    let actions = vec![accepted(), turn_started(), turn_ended(), json!({"exit":0})];
    on("instruct", actions)
}
