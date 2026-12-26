//! Going on with a past conversation in a new task: with a real daemon, and with the scripted tool
//! under the ID that the conversation had before.

mod support;

use devbox_cli::client::{Client, ClientError};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use support::chat::*;

/// A new conversation whose first instruction was answered.
async fn answered(client: &Client, request: Value) -> String {
    let id = start(client, request).await;
    items_when(client, &id, |items| !of_kind(items, "answer").is_empty()).await;
    state(client, &id, "idle").await;
    id
}

/// The same, closed.
async fn past_as(client: &Client, request: Value) -> String {
    let id = answered(client, request).await;
    ends(client, "agents.close", &id, false).await;
    state(client, &id, "closed").await;
    id
}

async fn past(chat: &Chat, client: &Client) -> String {
    past_as(client, chat.request("하나")).await
}

/// `agents.start` that goes on with the conversation of `id`, without a title or an instruction.
fn carry_on(id: &str) -> Value {
    let mut request = request(json!({"kind":"past","task":id}), "synth", "");
    request["title"] = Value::Null;
    request
}

fn alone(id: &str) -> Value {
    let mut request = carry_on(id);
    request["target"]["alone"] = json!(true);
    request
}

/// A new task that has opened the conversation of `id`.
async fn carried_on(client: &Client, request: Value) -> Value {
    let id = start(client, request).await;
    task_when(client, &id, |task| task["chat"]["process"] == "on").await
}

async fn may_go_on(client: &Client, id: &str) -> Value {
    let past = call(client, "agents.past", json!({"id":id})).await;
    past["carryOn"].clone()
}

/// What the tool was opened with, each time.
fn opens(chat: &Chat) -> Vec<Value> {
    let received = chat.received();
    let opens = received.iter().filter_map(|line| line.get("open"));
    opens.cloned().collect()
}

async fn tasks(chat: &Chat) -> usize {
    chat.query("SELECT id FROM agents_tasks").await.len()
}

/// Changes the stored task `id`.
async fn change_task(chat: &Chat, id: &str, change: &str) {
    let sql = format!("UPDATE agents_tasks SET body=json_set(body,{change}) WHERE id='{id}'");
    chat.execute(&sql).await;
}

fn id_of(task: &Value) -> &str {
    task["id"].as_str().expect("ID")
}

#[tokio::test]
async fn two_windows_carry_on_one_conversation() {
    let chat = Chat::launched();
    let (client, other) = (chat.daemon.client().await, chat.daemon.client().await);
    let mut request = chat.request("하나");
    request["title"] = json!("숨은 참새");
    let id = past_as(&client, request).await;
    assert_eq!(
        may_go_on(&client, &id).await,
        json!({"state":"ready","alone":false})
    );

    let answers = tokio::join!(
        client.raw_call("agents.start", carry_on(&id), None),
        other.raw_call("agents.start", carry_on(&id), None),
    );
    let (made, refused) = match answers {
        (Ok(made), Err(refused)) | (Err(refused), Ok(made)) => (made, refused),
        other => panic!("one of them: {other:?}"),
    };
    let made: Value = serde_json::from_str(&made).expect("JSON");
    let ClientError::Rpc { code, detail, .. } = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(code, "agents.conversation_held");
    let held = json!({"task":made["id"],"title":"숨은 참새"});
    assert_eq!(json!(detail), held);
    let new = id_of(&made);
    task_when(&client, new, |task| task["chat"]["process"] == "on").await;
    let reopened = opens(&chat);
    let reopened = reopened
        .iter()
        .filter(|open| open["conversation"].is_object());
    assert_eq!(reopened.count(), 1);
    assert_eq!(tasks(&chat).await, 2);
    let task = json!({"id":new,"title":"숨은 참새","closed":false});
    assert_eq!(
        may_go_on(&client, &id).await,
        json!({"state":"held","task":task})
    );
    let past = call(&client, "agents.past", json!({"id":id})).await;
    assert_eq!(past["after"], json!([task]));
    let past = call(&client, "agents.past", json!({"id":new})).await;
    assert_eq!(past["before"]["id"], json!(id));
    assert_eq!(past["carryOn"], json!({"state":"no","reason":"open"}));

    // Neither the title nor the tool's name of the conversation is anybody else's business.
    let conversation = opens(&chat)[1]["conversation"]["id"].clone();
    let log = chat.log();
    assert!(log.contains(&id), "{log}");
    for private in ["참새", conversation.as_str().expect("ID")] {
        assert!(!log.contains(private), "{private}: {log}");
    }

    // An ended one has it no more.
    ends(&client, "agents.close", new, false).await;
    assert_eq!(may_go_on(&client, &id).await["state"], "ready");
}

#[tokio::test]
async fn a_carried_on_conversation_keeps_its_id() {
    let mut chat = Chat::new();
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let project = project(&chat, &client, &[]).await;
    let mut request = chat.request("하나");
    request["target"]["projectId"] = json!(project);
    request["settings"] = json!({"permission":"wide"});
    let id = answered(&client, request).await;
    change(&client, &id, json!({"type":"pause"})).await;
    for words in ["two", "three"] {
        submit(&client, &id, words, "queue").await;
    }
    let image = json!({"id":id,"image":uuid::Uuid::new_v4().to_string(),"name":"a.png","size":8,
        "sha256":SHA256,"offset":0,"data":"iVBORw0KGgo="});
    call(&client, "agents.attach", image).await;
    let before = chat.record().await;
    assert_eq!(before["chosen"]["permission"], "wide");
    ends(&client, "agents.close", &id, false).await;

    let task = carried_on(&client, carry_on(&id)).await;
    let new = id_of(&task);
    assert_eq!(task["continues"], json!(id));
    assert_eq!(task["title"], "Chat");
    assert_eq!(task["location"], "directory");
    assert_eq!(task["workdir"], json!(chat.folder));
    assert_eq!(task["projectId"], json!(project));
    assert_eq!(task["mode"], "chat");
    assert_eq!(task.get("imported"), None);
    let opens = opens(&chat);
    let conversation = &before["conversation"];
    assert_eq!(opens[1]["conversation"], *conversation);
    assert_eq!(conversation["used"], json!(true));
    assert_eq!(opens[1]["settings"], json!({}));
    assert_eq!(opens[1]["reported"], json!({}));
    assert_eq!(opens[1].get("tokens"), None);
    assert_eq!(opens[1].get("fromTerminal"), None);
    let shown = call(&client, "agents.conversation", json!({"id":new})).await;
    assert_eq!(shown["chosen"].get("permission"), None);
    assert_eq!(shown["queue"]["items"], json!([]));
    let rows = async |table: &str, id: &str| {
        let sql = format!("SELECT chat FROM {table} WHERE chat='{id}'");
        chat.query(&sql).await.len()
    };
    for table in ["agents_instructions", "agents_images", "agents_items"] {
        assert_ne!(rows(table, &id).await, 0, "{table}");
        assert_eq!(rows(table, new).await, 0, "{table}");
    }
    // The rights of the request alone count.
    ends(&client, "agents.close", new, false).await;
    let mut request = carry_on(&id);
    request["settings"] = json!({"permission":"narrow"});
    request["title"] = json!("다른 제목");
    let task = carried_on(&client, request).await;
    assert_eq!(task["title"], "다른 제목");
    let shown = call(&client, "agents.conversation", json!({"id":task["id"]})).await;
    assert_eq!(shown["chosen"]["permission"], "narrow");
}

const SHA256: &str = "4c4b6a3be1314ab86138bef4314dde022e600960d8689a2c8f8631802d20dab6";

#[tokio::test]
async fn a_lost_answer_finds_its_own_task() {
    let mut chat = Chat::launched();
    let (client, other) = (chat.daemon.client().await, chat.daemon.client().await);
    let id = past(&chat, &client).await;
    let request = carry_on(&id);
    let (one, two) = tokio::join!(
        start(&client, request.clone()),
        start(&other, request.clone()),
    );
    assert_eq!(one, two);
    assert_eq!(start(&client, request.clone()).await, one);
    // The answer to a question about the conversation is no other request.
    let mut answered = request.clone();
    answered["target"]["alone"] = json!(true);
    assert_eq!(start(&client, answered).await, one);
    task_when(&client, &one, |task| task["chat"]["process"] == "on").await;

    chat.daemon.stop();
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    assert_eq!(start(&client, request.clone()).await, one);
    assert_eq!(tasks(&chat).await, 2);

    // Another conversation under the same number is another request.
    let mut other = request.clone();
    other["target"]["task"] = json!(one);
    let (code, _) = refused(&client, "agents.start", other).await;
    assert_eq!(code, "agents.request_reused");
    ends(&client, "agents.close", &one, false).await;
    call(&client, "agents.history_delete", json!({"ids":[one]})).await;
    let (code, _) = refused(&client, "agents.start", request).await;
    assert_eq!(code, "agents.task_deleted");
}

/// Both answers name `reason`, and there is no new task.
async fn cannot(chat: &Chat, client: &Client, id: &str, reason: &str) {
    let before = tasks(chat).await;
    let no = json!({"state":"no","reason":reason});
    assert_eq!(may_go_on(client, id).await, no, "{reason}");
    let refusal = refused(client, "agents.start", carry_on(id)).await;
    let expected = ("agents.past_unavailable".into(), json!({"reason":reason}));
    assert_eq!(refusal, expected);
    assert_eq!(tasks(chat).await, before, "{reason}");
}

#[tokio::test]
async fn each_reason_has_its_own_answer() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let folder = |name: &str| {
        let folder = chat.folder.join(name);
        std::fs::create_dir(&folder).expect("owned folder");
        folder
    };
    let in_folder = |path: &PathBuf| {
        let mut request = chat.request("하나");
        request["target"]["path"] = json!(path);
        request
    };

    let mut request = chat.request("");
    request["mode"] = json!("cli");
    let cli = start(&client, request).await;
    cannot(&chat, &client, &cli, "open").await;
    task_when(&client, &cli, |task| task["state"] != "preparing").await;
    let end = json!({"id":cli,"stopRunning":true});
    call(&client, "agents.close", end).await;
    cannot(&chat, &client, &cli, "command").await;

    let unused = chat.opened(&client).await;
    cannot(&chat, &client, &unused, "open").await;
    ends(&client, "agents.close", &unused, false).await;
    cannot(&chat, &client, &unused, "neverUsed").await;

    let gone = folder("gone");
    let id = past_as(&client, in_folder(&gone)).await;
    std::fs::remove_dir(&gone).expect("owned folder");
    cannot(&chat, &client, &id, "folderGone").await;

    // The same path leads to a folder that was renamed.
    let named = folder("named");
    let id = past_as(&client, in_folder(&named)).await;
    let renamed = chat.folder.join("renamed");
    std::fs::rename(&named, &renamed).expect("owned folder");
    std::os::unix::fs::symlink(&renamed, &named).expect("owned link");
    cannot(&chat, &client, &id, "folderGone").await;

    let id = past(&chat, &client).await;
    chat.execute(&format!(
        "UPDATE agents_chats SET body='{{' WHERE id='{id}'"
    ))
    .await;
    cannot(&chat, &client, &id, "unreadable").await;

    // The tool keeps one conversation, and it is the later one.
    let id = past(&chat, &client).await;
    past(&chat, &client).await;
    let failed = start(&client, carry_on(&id)).await;
    state(&client, &failed, "failed").await;
    let failure = call(&client, "agents.conversation", json!({"id":failed})).await;
    let why = json!({"type":"open","why":{"type":"gone"}});
    assert_eq!(failure["failure"], why);
    assert_eq!(get(&client, &id).await["state"], "closed");
    // Known from now on, also while the task that found it out is open.
    cannot(&chat, &client, &id, "recordGone").await;
    ends(&client, "agents.close", &failed, false).await;
    cannot(&chat, &client, &id, "recordGone").await;

    // What is not a question about the conversation.
    let (code, _) = refused(&client, "agents.start", carry_on("a")).await;
    assert_eq!(code, "agents.not_found");
    let id = past(&chat, &client).await;
    for (field, value) in [("mode", json!("cli")), ("profile", json!("claude"))] {
        let mut request = carry_on(&id);
        request[field] = value;
        let (code, _) = refused(&client, "agents.start", request).await;
        assert_eq!(code, "agents.invalid_input", "{field}");
    }
    call(&client, "agents.history_delete", json!({"ids":[id]})).await;
    for method in ["agents.start", "agents.past"] {
        let params = match method {
            "agents.start" => carry_on(&id),
            _ => json!({"id":id}),
        };
        let (code, _) = refused(&client, method, params).await;
        assert_eq!(code, "agents.task_deleted", "{method}");
    }
}

#[tokio::test]
async fn an_imported_talk_asks_every_time() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let first = past(&chat, &client).await;
    change_task(&chat, &first, "'$.imported',json('true')").await;
    let asks = async |id: &str| {
        let ready = json!({"state":"ready","alone":true});
        assert_eq!(may_go_on(&client, id).await, ready);
        let (code, _) = refused(&client, "agents.start", carry_on(id)).await;
        assert_eq!(code, "agents.confirm_alone");
    };
    asks(&first).await;
    let second = carried_on(&client, alone(&first)).await;
    assert_eq!(second["imported"], json!(true));
    let second = id_of(&second);
    ends(&client, "agents.close", second, false).await;
    call(&client, "agents.history_delete", json!({"ids":[first]})).await;
    asks(second).await;
    let third = carried_on(&client, alone(second)).await;
    assert_eq!(third["imported"], json!(true));
}

#[tokio::test]
async fn an_old_work_folder_is_shared_as_a_folder() {
    let mut chat = Chat::new();
    let config = profile("synth", &chat.script);
    chat.daemon
        .write_config(&format!("[agents]\ncleanup_after_close=false\n{config}"));
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let project = project(&chat, &client, &[]).await;
    let id = answered(&client, in_worktree(&project)).await;
    let before = get(&client, &id).await;
    let worktree = before["worktreePath"].as_str().expect("work folder");
    let commit = ["commit", "--allow-empty", "-qm", "work"];
    chat.daemon.git(Path::new(worktree), &commit);
    // With a squash its commits would be nowhere else, and nothing of it be offered for cleanup.
    let mut merge = ending(&client, "agents.merge", &id, false).await;
    merge["strategy"] = json!("merge");
    call(&client, "agents.merge", merge).await;
    let shown = call(&client, "agents.past", json!({"id":id})).await;
    let leaves = json!({"folder":worktree,"branch":before["branch"],"record":null,"cleanup":true});
    assert_eq!(shown["leaves"], leaves);

    let task = carried_on(&client, carry_on(&id)).await;
    assert_eq!(task["location"], "directory");
    assert_eq!(task["workdir"], json!(worktree));
    for field in ["worktreePath", "branch", "baseBranch"] {
        assert_eq!(task[field], Value::Null, "{field}");
    }
    assert_eq!(task["projectId"], json!(project));
    let clean = json!({"projectId":project,"worktrees":[worktree],"branches":[]});
    let (code, detail) = refused(&client, "agents.cleanup", clean.clone()).await;
    assert_eq!(code, "agents.folder_in_use", "{detail}");
    ends(&client, "agents.close", id_of(&task), false).await;
    call(&client, "agents.cleanup", clean).await;
    assert!(!Path::new(worktree).exists());
    let shown = call(&client, "agents.past", json!({"id":id})).await;
    let no = json!({"state":"no","reason":"folderGone"});
    assert_eq!(shown["carryOn"], no);
    assert_eq!(shown["leaves"]["folder"], Value::Null);
    // The branch is still owned and offered until the user cleans it up too.
    assert_eq!(shown["leaves"]["branch"], before["branch"]);
    assert_eq!(shown["leaves"]["cleanup"], json!(true));
    let clean = json!({"projectId":project,"worktrees":[],"branches":[before["branch"]]});
    call(&client, "agents.cleanup", clean).await;
    let shown = call(&client, "agents.past", json!({"id":id})).await;
    assert_eq!(shown["leaves"]["branch"], Value::Null);
    assert_eq!(shown["leaves"]["cleanup"], json!(false));
}

#[tokio::test]
async fn each_place_is_kept() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let project = project(&chat, &client, &[]).await;
    let managed = json!({"kind":"managed","projectId":project});
    let own = json!({"kind":"project","projectId":project});
    for (target, location, end) in [
        (managed, "managed", "agents.close"),
        (own, "project", "agents.discard"),
    ] {
        let id = answered(&client, request(target, "synth", "하나")).await;
        ends(&client, end, &id, false).await;
        let before = get(&client, &id).await;
        let task = carried_on(&client, carry_on(&id)).await;
        assert_eq!(task["location"], location);
        for field in ["workdir", "projectId", "baseBranch"] {
            assert_eq!(task[field], before[field], "{location} {field}");
        }
        ends(&client, end, id_of(&task), false).await;
    }
    let made = std::fs::read_dir(&chat.daemon.paths.work_dir).expect("work folders");
    assert_eq!(made.count(), 1, "no folder is made for it");
}

/// As `agents.to_terminal` leaves a task whose terminal went on to another conversation, closed.
#[tokio::test]
async fn a_talk_comes_back_from_a_terminal() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let id = past(&chat, &client).await;
    let moved = "'$.mode','cli','$.wasChat',json('true'),'$.sessionId','typed'";
    change_task(&chat, &id, moved).await;
    let mut kept = chat.script.clone().into_os_string();
    kept.push(".state.json");
    let state = std::fs::read_to_string(&kept).expect("the tool's state");
    let mut state: Value = serde_json::from_str(&state).expect("JSON");
    state["conversation"] = json!("typed");
    std::fs::write(&kept, state.to_string()).expect("the tool's state");

    let task = carried_on(&client, carry_on(&id)).await;
    assert_eq!(task["mode"], "chat");
    assert_eq!(task.get("wasChat"), None);
    assert_eq!(task["sessionId"], Value::Null);
    let opened = opens(&chat).pop().expect("open");
    assert_eq!(opened["conversation"], json!({"id":"typed","used":true}));
    assert_eq!(opened["fromTerminal"], json!(true));
    // It has opened, so nobody else has it: the next one does not wait for that.
    let new = id_of(&task);
    ends(&client, "agents.close", new, false).await;
    carried_on(&client, carry_on(new)).await;
    let opened = opens(&chat).pop().expect("open");
    assert_eq!(opened.get("fromTerminal"), None);
}
