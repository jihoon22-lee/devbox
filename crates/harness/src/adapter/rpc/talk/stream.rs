//! The answer and the thinking as they stream in.

use super::{Talk, tell};
use crate::adapter::rpc::wire::odd;
use crate::adapter::{Event, Step};
use crate::model::text::{Cleaner, clean};
use crate::model::{ChatItemBody, ItemStatus};
use serde::{Deserialize, Serialize};

/// How a text ends that the tool cut to fit a line.
const ELIDED: &str = " chars elided for RPC frame]";

/// An answer or a thinking that is still streaming. Its text is not kept.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Streaming {
    /// `None` until there is something to show.
    pub(super) key: Option<String>,
    cleaner: Cleaner,
    /// Not a thinking.
    pub(super) answer: bool,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Updated {
    #[serde(deserialize_with = "odd")]
    pub(super) assistant_message_event: Piece,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Piece {
    #[serde(rename = "type", deserialize_with = "odd")]
    kind: String,
    #[serde(deserialize_with = "odd")]
    content_index: u64,
    #[serde(deserialize_with = "odd")]
    delta: String,
    #[serde(deserialize_with = "odd")]
    content: Option<String>,
}

fn elided(text: &str) -> bool {
    let count = text
        .strip_suffix(ELIDED)
        .and_then(|rest| rest.rsplit_once("\n…["));
    count.is_some_and(|(_, count)| count.parse::<u64>().is_ok())
}

impl Talk {
    /// A `text_*` or `thinking_*` of the answer that streams.
    pub(super) fn piece(&mut self, step: &mut Step, piece: Piece) {
        let index = piece.content_index;
        let body: fn(String) -> ChatItemBody = match piece.kind.as_str() {
            "text_delta" | "text_end" => |text| ChatItemBody::Answer {
                text,
                questions: Vec::new(),
            },
            "thinking_delta" | "thinking_end" => |text| ChatItemBody::Thinking { text },
            _ => return,
        };
        if piece.kind.ends_with("_delta") {
            let answer = piece.kind == "text_delta";
            let streaming = self.texts.entry(index).or_default();
            streaming.answer = answer;
            let text = streaming.cleaner.push(&piece.delta);
            if text.is_empty() {
                return;
            }
            if let Some(key) = streaming.key.clone() {
                step.events.push(Event::Append { key, text });
                return;
            }
            self.accept_first(step);
            self.showing |= answer;
            let (key, turn) = self.next_key();
            self.texts.entry(index).or_default().key = Some(key.clone());
            tell(step, key, turn, true, body(text));
            return;
        }
        let shown = self
            .texts
            .remove(&index)
            .and_then(|streaming| streaming.key);
        // What was shown is more than a text that was cut to fit the line.
        let fits = |content: &String| shown.is_none() || !elided(content);
        let Some(whole) = piece.content.filter(fits) else {
            if let Some(key) = shown {
                step.events.push(Event::Closed {
                    key,
                    status: ItemStatus::Done,
                });
            }
            return;
        };
        let text = clean(&whole);
        if shown.is_none() && text.is_empty() {
            return;
        }
        self.accept_first(step);
        let (key, turn) = match shown {
            Some(key) => (key, self.turn_id()),
            None => self.next_key(),
        };
        if piece.kind == "text_end" {
            self.showing = true;
            self.showed(&text);
        }
        tell(step, key, turn, false, body(text));
    }

    pub(super) fn close_texts(&mut self, step: &mut Step, status: ItemStatus) {
        for key in std::mem::take(&mut self.texts)
            .into_values()
            .filter_map(|streaming| streaming.key)
        {
            step.events.push(Event::Closed { key, status });
        }
    }
}
