//! A trace's reply to a request of Codex as the answer the app would give.

use crate::model::{ChatAnswer, ChatAsk, ChatChoice, ChatRequest, FieldAnswer, check_answer};
use serde_json::Value;

/// `None` for a reply the card does not offer, such as an amendment or a made-up decision.
pub(super) fn of(card: &ChatRequest, result: &Value) -> Option<ChatAnswer> {
    let answer = answer(card, result)?;
    check_answer(card, &answer).ok().map(|()| answer)
}

fn answer(card: &ChatRequest, result: &Value) -> Option<ChatAnswer> {
    let choice = |choice| Some(ChatAnswer::Choice { choice });
    let fields = |fields: Vec<FieldAnswer>| Some(ChatAnswer::Fields { fields });
    let field = |name: &String, values: Vec<&Value>| FieldAnswer {
        name: name.clone(),
        values: values
            .iter()
            .map(|value| match value {
                Value::String(text) => text.clone(),
                value => value.to_string(),
            })
            .collect(),
    };
    if let Some(decision) = result["decision"].as_str() {
        return match decision {
            "accept" => choice(ChatChoice::AllowOnce),
            "acceptForSession" => choice(ChatChoice::AllowChat),
            "decline" => choice(ChatChoice::Refuse),
            "cancel" => choice(ChatChoice::RefuseAndStop),
            _ => None,
        };
    }
    if let Some(granted) = result["permissions"].as_object() {
        return choice(if granted.is_empty() {
            ChatChoice::Refuse
        } else {
            ChatChoice::AllowOnce
        });
    }
    if let Some(answers) = result["answers"].as_object() {
        let answers = answers.iter().map(|(name, one)| {
            let values = one["answers"].as_array().map(|v| v.iter().collect());
            field(name, values.unwrap_or_default())
        });
        return fields(answers.collect());
    }
    match (result["action"].as_str()?, result["content"].as_object()) {
        ("decline", _) => choice(ChatChoice::Refuse),
        ("accept", Some(content)) if !content.is_empty() => {
            let content = content.iter();
            fields(
                content
                    .map(|(name, value)| field(name, vec![value]))
                    .collect(),
            )
        }
        ("accept", _) => choice(match card.ask {
            ChatAsk::Permission { .. } => ChatChoice::AllowOnce,
            ChatAsk::Question { .. } => ChatChoice::Accept,
        }),
        _ => None,
    }
}
