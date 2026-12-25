//! What a conversation shows, and an answer to a card of it.

use super::chat::{items, items_when};
use devbox_cli::client::Client;
use serde_json::{Value, json};

/// The kind and the text of each item, oldest first.
pub async fn said(client: &Client, id: &str) -> Vec<(String, String)> {
    let part = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let items = items(client, id).await;
    items
        .iter()
        .map(|item| {
            let body = &item["body"];
            (part(&body["kind"]), part(&body["text"]))
        })
        .collect()
}

pub fn exchange(asked: &str, answered: &str) -> Vec<(String, String)> {
    vec![
        ("user".into(), asked.into()),
        ("answer".into(), answered.into()),
    ]
}

/// The open card of a request, once it is there.
pub async fn card(client: &Client, id: &str) -> Value {
    let open =
        |item: &Value| item["body"]["kind"] == "request" && item["body"]["state"]["type"] == "open";
    let items = items_when(client, id, |items| items.iter().any(open)).await;
    items.into_iter().find(|item| open(item)).expect("card")
}

/// The answer that picks the option the tool gave this name.
pub fn own(card: &Value, label: &str) -> Value {
    let options = card["body"]["options"].as_array().expect("options");
    let found = options.iter().find(|option| option["label"] == label);
    let value = &found.expect(label)["value"];
    json!({"type":"fields","fields":[{"name":"option","values":[value]}]})
}

pub fn response(id: &str, card: &Value, choice: &str) -> Value {
    json!({"id":id,"generation":1,"request":card["body"]["id"],"shown":card["shown"],
        "answer":{"type":"choice","choice":choice}})
}
