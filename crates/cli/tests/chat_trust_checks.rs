//! Who is not asked about the settings files of a folder, and what is told when they cannot be read.

mod support;

use serde_json::{Value, json};
use support::{chat::*, trust::*};

#[tokio::test]
async fn a_window_of_an_older_generation_is_not_asked() {
    let chat = Chat::launched();
    let said = json!({"conversation":"$id","version":"1.0.0","replaced":false});
    let leaves = vec![event("opened", said), json!({"exit":0})];
    chat.write_script(on("open", leaves));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "").await;
    off(&client, &id).await;
    call(&client, "agents.reopen", reopening(&id, 1)).await;
    task_when(&client, &id, |task| {
        task["chat"]["generation"] == 2 && task["chat"]["process"] == "off"
    })
    .await;
    let of = |mut request: Value, generation: u32| {
        request["generation"] = json!(generation);
        request
    };
    let queue = |change: &str| json!({"id":id,"change":{"type":change}});
    call(&client, "agents.queue", of(queue("pause"), 2)).await;
    let waits = submission(&id, "a", text("a"), "queue");
    call(&client, "agents.submit", of(waits, 2)).await;
    put(&chat.folder, CONFIG);
    let send = submission(&id, "b", text("b"), "send");
    let question = asked(&client, "agents.submit", of(send.clone(), 2)).await;
    for (method, request) in [("agents.submit", send), ("agents.queue", queue("resume"))] {
        let old = of(request, 1);
        for request in [old.clone(), with(&old, &question, "use")] {
            let (code, detail) = refused(&client, method, request).await;
            assert_eq!(code, "agents.chat_changed", "{method}");
            assert_eq!(detail["generation"], 2);
        }
    }
    let answers = chat.query("SELECT path FROM agents_folder_trust").await;
    assert_eq!(answers, Vec::<String>::new());
    assert_eq!(chat.rows().await, ["a:queued"]);
}

#[tokio::test]
async fn a_project_folder_that_was_moved_is_the_one_that_is_named() {
    let chat = Chat::launched();
    chat.write_script(answers_and_leaves());
    let client = chat.daemon.client().await;
    let project = project(&chat, &client, &[]).await;
    let id = start(&client, in_worktree(&project)).await;
    off(&client, &id).await;
    let repo = chat.daemon.home.path().join("projects/app");
    let repo = repo.canonicalize().expect("project");
    std::fs::rename(&repo, repo.with_extension("moved")).expect("move");
    let (code, detail) = refused(&client, "agents.reopen", reopening(&id, 1)).await;
    assert_eq!(code, "agents.folder_invalid");
    assert_eq!(detail["path"], json!(repo));
    assert_eq!(get(&client, &id).await["chat"]["generation"], 1);
}

#[tokio::test]
async fn a_last_look_that_fails_says_so_without_a_name() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let project = project(&chat, &client, &[]).await;
    let repo = chat.daemon.home.path().join("projects/app");
    chat.daemon.git(&repo, &["checkout", "-q", "-b", "other"]);
    put(&repo, CONFIG);
    chat.daemon.git(&repo, &["add", CONFIG]);
    chat.daemon.git(&repo, &["commit", "-qm", "config"]);
    chat.daemon.git(&repo, &["checkout", "-q", "-"]);
    // Only the work folder has a file, so only the last look reads the answers.
    chat.execute("ALTER TABLE agents_folder_trust RENAME TO away")
        .await;
    let mut request = in_worktree(&project);
    request["target"]["baseBranch"] = json!("other");
    let id = start(&client, request).await;
    let task = state(&client, &id, "failed").await;
    assert_eq!(task["reason"], "start_failed");
    assert_eq!(chat.received(), Vec::<Value>::new());
    let log = chat.log();
    let line = log.lines().find(|line| line.contains("last look"));
    let line = line.expect("logged");
    assert!(line.contains(&id) && line.contains("generation"), "{line}");
    assert!(line.contains("internal"), "{line}");
    for private in [
        "projects",
        "synthetic",
        "config.json",
        "agents_folder_trust",
    ] {
        assert!(!line.contains(private), "{line}");
    }
}
