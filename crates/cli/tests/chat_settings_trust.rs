//! A setting the tool has to be opened again for, in a folder whose settings files nobody has
//! answered for yet. With a real daemon and the scripted tool.

mod support;

use devbox_cli::client::Client;
use serde_json::{Value, json};
use std::time::Duration;
use support::{chat::*, settings::*, trust::*};

const QUESTION: &str = "폴더의 도구 설정을 확인해야 이어 갑니다";

fn wide() -> Value {
    set("permission", json!("wide"))
}

fn yes() -> Value {
    json!({"widen":true})
}

/// The permission was changed during a turn with A behind it, and until its end the folder got a
/// settings file. `paused`: the user stopped the queue as well.
async fn asks_after_a_turn(paused: bool) -> (Chat, Client, String) {
    asks_after(vec![], Some(paused)).await
}

/// `also`: what the tool does in the turn. `reserves`: A waits, in a queue that is stopped or not.
async fn asks_after(also: Vec<Value>, reserves: Option<bool>) -> (Chat, Client, String) {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let mut turn = held_turn(&gate);
    turn.extend(also);
    turn.push(turn_ended());
    chat.write_script(json!([rule("instruct", turn)]));
    let client = chat.daemon.client().await;
    let id = opened_with(&chat, &client, json!({"permission":"narrow"})).await;
    submit(&client, &id, "go", "send").await;
    turn_open(&chat).await;
    if let Some(paused) = reserves {
        submit(&client, &id, "A", "queue").await;
        if paused {
            change(&client, &id, json!({"type":"pause"})).await;
        }
    }
    configure(&client, &id, wide(), yes()).await;
    put(&chat.folder, CONFIG);
    chat.write_script(json!([]));
    lift(&gate);
    task_when(&client, &id, |task| {
        task["attention"]["message"] == QUESTION
    })
    .await;
    (chat, client, id)
}

/// It still waits in the first generation, with the queue stopped as `paused`, and nothing was told
/// after the notice number `told`.
async fn still_asks(client: &Client, id: &str, paused: &str, told: &Value) {
    tokio::time::sleep(Duration::from_millis(300)).await;
    let read = conversation(client, id).await;
    assert_eq!(read["generation"], 1);
    assert_eq!(read["queue"]["paused"], paused);
    assert_eq!(pending(&read), ("waiting".into(), json!("wide")));
    assert_eq!(&get(client, id).await["attention"]["seq"], told);
}

async fn told(client: &Client, id: &str) -> Value {
    let task = state(client, id, "idle").await;
    assert_eq!(task["attention"]["message"], QUESTION);
    task["attention"]["seq"].clone()
}

#[tokio::test]
async fn a_setting_that_must_ask_about_the_folder_waits() {
    let (chat, client, id) = asks_after_a_turn(false).await;
    let seq = told(&client, &id).await;
    still_asks(&client, &id, "trust", &seq).await;
    let resume = json!({"id":id,"generation":1,"change":{"type":"resume"}});
    let question = asked(&client, "agents.queue", resume.clone()).await;
    still_asks(&client, &id, "trust", &seq).await;
    call(&client, "agents.queue", with(&resume, &question, "use")).await;
    accepted_as(&chat, "A").await;
    let read = conversation(&client, &id).await;
    assert_eq!(read["generation"], 2);
    assert!(settled(&read), "{read}");
    let opened = &opens(&chat)[1];
    assert_eq!(opened["settings"]["permission"], "wide");
    assert_eq!(opened["trust"], "use");
    assert_eq!(chat.told(), ["go", "A"]);
}

#[tokio::test]
async fn an_answer_takes_the_question_away() {
    let (_chat, client, id) = asks_after(vec![], None).await;
    let resume = json!({"id":id,"generation":1,"change":{"type":"resume"}});
    let question = asked(&client, "agents.queue", resume.clone()).await;
    call(&client, "agents.queue", with(&resume, &question, "use")).await;
    let read = on_in(&client, &id, 2).await;
    assert!(settled(&read), "{read}");
    assert_eq!(state(&client, &id, "idle").await["attention"], Value::Null);
}

/// The folder comes first. What still runs is looked at right before the tool would end.
#[tokio::test]
async fn what_still_runs_is_asked_about_after_the_folder() {
    let server = json!({"spawn":["sleep","300"]});
    let (chat, client, id) = asks_after(vec![server], None).await;
    let seq = told(&client, &id).await;
    still_asks(&client, &id, "trust", &seq).await;
    let resume = json!({"id":id,"generation":1,"change":{"type":"resume"}});
    let question = asked(&client, "agents.queue", resume.clone()).await;
    call(&client, "agents.queue", with(&resume, &question, "use")).await;
    let read = conversation_when(&client, &id, |read| pending(read).0 == "confirm").await;
    assert_eq!(read["generation"], 1);
    assert_eq!(opens(&chat).len(), 1);
}

#[tokio::test]
async fn a_stopped_queue_does_not_hide_the_question() {
    let (mut chat, client, id) = asks_after_a_turn(true).await;
    let seq = told(&client, &id).await;
    // Another write does not have it tried again, and neither does the next daemon.
    change(&client, &id, json!({"type":"pause"})).await;
    still_asks(&client, &id, "user", &seq).await;
    drop(client);
    chat.terminate(PATIENCE).await;
    chat.relaunch();
    let client = chat.daemon.client().await;
    on_in(&client, &id, 1).await;
    still_asks(&client, &id, "user", &seq).await;
    assert_eq!(opens(&chat).len(), 1);

    // What the user types needs the answer too. The queue stays stopped for what stopped it.
    let typed = submission(&id, "typed", text("typed"), "send");
    let question = asked(&client, "agents.submit", typed.clone()).await;
    call(&client, "agents.submit", with(&typed, &question, "use")).await;
    accepted_as(&chat, "typed").await;
    let read = conversation(&client, &id).await;
    assert_eq!(read["generation"], 2);
    assert_eq!(read["queue"]["paused"], "user");
    assert_eq!(chat.told(), ["go", "typed"]);
    assert_eq!(opens(&chat)[1]["settings"]["permission"], "wide");
}

#[tokio::test]
async fn a_change_taken_back_asks_nothing() {
    let (chat, client, id) = asks_after_a_turn(false).await;
    let read = configure(&client, &id, cancel("permission"), json!({})).await;
    assert!(settled(&read), "{read}");
    assert_eq!(read["queue"]["paused"], Value::Null);
    assert_eq!(read["chosen"]["permission"], "narrow");
    accepted_as(&chat, "A").await;
    assert_eq!(conversation(&client, &id).await["generation"], 1);
    assert_eq!(opens(&chat).len(), 1);

    // With a queue that stays stopped nothing else takes the question away.
    let (_chat, client, id) = asks_after_a_turn(true).await;
    let read = configure(&client, &id, cancel("permission"), json!({})).await;
    assert_eq!(read["queue"]["paused"], "user");
    assert_eq!(state(&client, &id, "idle").await["attention"], Value::Null);
}

#[tokio::test]
async fn a_change_asks_about_the_folder_before_it_is_stored() {
    let chat = Chat::launched();
    let turn = vec![
        accepted(),
        turn_started(),
        json!({"spawn":["sleep","300"]}),
        turn_ended(),
    ];
    chat.write_script(json!([rule("instruct", turn)]));
    let client = chat.daemon.client().await;
    let id = opened_with(&chat, &client, json!({"permission":"narrow"})).await;
    submit(&client, &id, "go", "send").await;
    accepted_as(&chat, "go").await;
    state(&client, &id, "idle").await;
    put(&chat.folder, CONFIG);
    let (code, question) = not_configured(&client, &id, wide(), yes()).await;
    assert_eq!(code, "agents.folder_trust");
    // Then comes what ends with the tool.
    let params = configuration(&client, &id, wide(), yes()).await;
    let params = with(&params, &question, "use");
    let params = confirmed(&client, "agents.configure", params).await;
    assert_eq!(conversation(&client, &id).await["generation"], 1);
    let changed = call(&client, "agents.configure", params).await;
    assert_eq!(changed["generation"], 2);
    let read = on_in(&client, &id, 2).await;
    assert_eq!(read["folderSettings"], "use");

    // With this file in use the folder decides the permission: no choice of one can be kept.
    put(&chat.folder, RIGHTS);
    let narrow = set("permission", json!("narrow"));
    let (_, question) = not_configured(&client, &id, narrow.clone(), json!({})).await;
    let answer = json!({"trust":{"digest":question["digest"],"answer":"use"}});
    let (code, detail) = not_configured(&client, &id, narrow, answer).await;
    assert_eq!(code, "agents.setting_unknown");
    assert_eq!(detail, json!({"key":"permission"}));
}
