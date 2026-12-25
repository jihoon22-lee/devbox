//! A tool's own report and the changes of its folder can be different.

mod support;

use serde_json::json;
use support::{chat::*, scripted::*};

#[tokio::test]
async fn another_writer_is_never_part_of_a_turn() {
    let run = Scripted::with(Tool::Codex, json!({"words":true}));
    let chat = run.chat();
    chat.daemon.git_repo("work");
    let client = chat.daemon.client().await;
    let a = start(&client, run.request("edit: a.txt")).await;
    let b = start(&client, run.request("edit: b.txt")).await;
    for id in [&a, &b] {
        state(&client, id, "idle").await;
    }
    std::fs::write(chat.folder.join("c.txt"), "outside").expect("owned file");
    let opened = call(&client, "folders.open", json!({"task":a})).await;
    let all = call(&client, "folders.changes", json!({"view":opened["id"]})).await;
    assert_eq!(all["items"].as_array().expect("changes").len(), 3, "{all}");
    for (id, name) in [(a, "a.txt"), (b, "b.txt")] {
        let turn = call(&client, "agents.turn_changes", json!({"id":id})).await;
        let files = turn["files"].as_array().expect("files");
        assert_eq!(files.len(), 1, "{turn}");
        assert_eq!(
            chat.folder.join(files[0]["path"].as_str().expect("path")),
            chat.folder.join(name)
        );
        assert_eq!(turn["running"], false);
    }
}
