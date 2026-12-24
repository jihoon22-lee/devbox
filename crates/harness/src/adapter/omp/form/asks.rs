//! The answer of the model that a form of `ask` comes after.

use crate::adapter::rpc::wire::{Line, odd};
use crate::model::text::short_id;
use serde::Deserialize;
use serde_json::value::RawValue;
use std::collections::BTreeSet;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Messaged {
    #[serde(deserialize_with = "odd")]
    message: Answered,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Answered {
    #[serde(deserialize_with = "odd")]
    role: String,
    #[serde(deserialize_with = "odd")]
    content: Vec<Box<RawValue>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Block {
    #[serde(rename = "type", deserialize_with = "odd")]
    kind: String,
    #[serde(deserialize_with = "odd")]
    id: String,
    #[serde(deserialize_with = "odd")]
    name: String,
}

/// The calls of `ask` that an answer of the model names, which its forms come before. `None` for
/// the end of another message.
pub(in super::super) fn asks(line: &Line<'_>) -> Option<BTreeSet<String>> {
    let message = line.read::<Messaged>().message;
    if message.role != "assistant" {
        return None;
    }
    let ask = |block: &Block| block.kind == "toolCall" && block.name == "ask";
    Some(
        message
            .content
            .iter()
            .filter_map(|raw| serde_json::from_str::<Block>(raw.get()).ok())
            .filter(ask)
            .map(|block| short_id(&block.id))
            .collect(),
    )
}
