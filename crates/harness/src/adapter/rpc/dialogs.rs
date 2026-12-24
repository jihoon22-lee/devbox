//! What a tool or an extension asks the user while it waits, and the way back.

use super::pipe::Pipe;
use super::talk::Talk;
use super::wire::odd;
use crate::adapter::{Event, ItemUpdate, Step};
use crate::model::text::visible;
use crate::model::{
    ChatAnswer, ChatAsk, ChatChoice, ChatField, ChatItemBody, ChatRequest, FieldKind, FieldOption,
    NoticeCode, NoticeLevel, RequestState,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

/// The one field of a card.
const FIELD: &str = "value";
/// How long after its time a dialog is taken to have closed by itself.
const MARGIN: u64 = 1000;

/// `extension_ui_request`, as far as it is read.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Asked {
    #[serde(deserialize_with = "odd")]
    pub id: String,
    #[serde(deserialize_with = "odd")]
    pub method: String,
    #[serde(deserialize_with = "odd")]
    pub title: String,
    #[serde(deserialize_with = "odd")]
    pub message: String,
    #[serde(deserialize_with = "odd")]
    pub placeholder: String,
    #[serde(deserialize_with = "odd")]
    pub prefill: Option<String>,
    #[serde(deserialize_with = "odd")]
    pub options: Vec<Value>,
    #[serde(deserialize_with = "odd")]
    pub timeout: Option<u64>,
    #[serde(deserialize_with = "odd")]
    pub notify_type: String,
}

/// How the answer of a dialog is written.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Reply {
    #[default]
    Value,
    Confirm,
}

pub struct Card {
    pub ask: ChatAsk,
    pub answers: Vec<ChatChoice>,
    pub complete: bool,
    pub reply: Reply,
}

/// The card of a method both tools have. `None` for any other.
pub fn card(asked: &Asked) -> Option<Card> {
    let lines = |parts: &[&str]| {
        let said: Vec<&str> = parts.iter().copied().filter(|p| !p.is_empty()).collect();
        visible(&said.join("\n"))
    };
    let field = |label: &str, kind| ChatField {
        name: FIELD.into(),
        label: label.into(),
        kind,
        ..ChatField::default()
    };
    let title = asked.title.as_str();
    let mut complete = true;
    let mut answers = vec![ChatChoice::Refuse];
    let mut reply = Reply::Value;
    let (text, fields) = match asked.method.as_str() {
        "select" => {
            let options: Vec<FieldOption> = asked
                .options
                .iter()
                .filter_map(Value::as_str)
                .map(|value| FieldOption {
                    value: value.into(),
                    label: visible(value),
                    description: None,
                })
                .collect();
            complete = options.len() == asked.options.len();
            let pick = ChatField {
                options,
                required: true,
                ..field("고르기", FieldKind::One)
            };
            (lines(&[title]), vec![pick])
        }
        "confirm" => {
            answers = vec![ChatChoice::Accept, ChatChoice::Refuse];
            reply = Reply::Confirm;
            (lines(&[title, &asked.message]), Vec::new())
        }
        "input" => {
            let text = lines(&[title, &asked.placeholder]);
            (text, vec![field("답", FieldKind::Text)])
        }
        "editor" => {
            let filled = ChatField {
                // Goes back to the tool as it is, like the value of an option.
                preset: asked.prefill.iter().cloned().collect(),
                ..field("답", FieldKind::Text)
            };
            (lines(&[title]), vec![filled])
        }
        _ => return None,
    };
    Some(Card {
        ask: ChatAsk::Question { text, fields },
        answers,
        complete,
        reply,
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Dialog {
    /// The tool's own id.
    to: String,
    turn: Option<String>,
    /// In milliseconds. The tool goes on by itself after it and does not say so.
    timeout: Option<u64>,
    reply: Reply,
}

/// The dialogs the tool waits for, by our id of the request.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Dialogs {
    open: BTreeMap<String, Dialog>,
}

fn cancelled(step: &mut Step, pipe: &mut Pipe, to: &str) {
    pipe.reply(step, None, to, json!({"cancelled": true}));
}

fn closed(step: &mut Step, request: String) {
    step.events.push(Event::RequestClosed { request });
}

impl Dialogs {
    /// One `extension_ui_request` of an open conversation. `draw` makes the card; the tools differ
    /// in it.
    pub fn asked(
        &mut self,
        step: &mut Step,
        pipe: &mut Pipe,
        talk: &mut Talk,
        asked: &Asked,
        draw: impl FnOnce(&Asked, &Talk) -> Option<Card>,
    ) {
        match asked.method.as_str() {
            "notify" => {
                let level = match asked.notify_type.as_str() {
                    "warning" => NoticeLevel::Warning,
                    "error" => NoticeLevel::Error,
                    _ => NoticeLevel::Info,
                };
                return talk.notice(step, level, NoticeCode::Tool, &asked.message);
            }
            // For places of a terminal and the tool's own login. No answer is awaited.
            "setStatus" | "setWidget" | "setTitle" | "set_editor_text" | "open_url" => return,
            _ => {}
        }
        if asked.id.is_empty() {
            return;
        }
        let Some(card) = draw(asked, talk) else {
            cancelled(step, pipe, &asked.id);
            let method = visible(&asked.method);
            let (level, code) = (NoticeLevel::Warning, NoticeCode::UnknownRequest);
            return talk.notice(step, level, code, &method);
        };
        // The user has said to stop: nothing more is asked of them.
        if talk.turn.as_ref().is_some_and(|turn| turn.stopping) {
            return cancelled(step, pipe, &asked.id);
        }
        let request = talk.request_id(&asked.id);
        let turn = talk.turn.as_ref().map(|turn| turn.id.clone());
        let mut body = ChatItemBody::Request(ChatRequest {
            id: request.clone(),
            about: None,
            ask: card.ask,
            answers: card.answers,
            complete: card.complete,
            state: RequestState::Open,
        });
        body.bound();
        step.events.push(Event::Item(ItemUpdate {
            key: request.clone(),
            turn: turn.clone(),
            open: true,
            body,
        }));
        let dialog = Dialog {
            to: asked.id.clone(),
            turn,
            timeout: asked.timeout,
            reply: card.reply,
        };
        self.open.insert(request, dialog);
    }

    pub fn answer(&mut self, step: &mut Step, pipe: &mut Pipe, request: &str, answer: &ChatAnswer) {
        let Some(dialog) = self.open.get(request) else {
            return closed(step, request.to_owned());
        };
        let fields = match (&dialog.reply, answer) {
            (Reply::Confirm, ChatAnswer::Choice { choice }) => {
                json!({"confirmed": *choice == ChatChoice::Accept})
            }
            // Anything else refuses.
            (Reply::Confirm, ChatAnswer::Fields { .. }) => json!({"confirmed": false}),
            (Reply::Value, ChatAnswer::Fields { fields }) => {
                let typed = fields.iter().find(|field| field.name == FIELD);
                let value = typed.and_then(|field| field.values.first());
                json!({"value": value.map_or("", String::as_str)})
            }
            (Reply::Value, ChatAnswer::Choice { .. }) => json!({"cancelled": true}),
        };
        pipe.reply(step, Some(request), &dialog.to, fields);
    }

    /// The answer has reached the tool.
    pub fn wrote(&mut self, step: &mut Step, request: &str) {
        self.open.remove(request);
        closed(step, request.to_owned());
    }

    /// Takes out what `gone` picks, with a `RequestClosed` for each.
    fn close_where(&mut self, step: &mut Step, gone: impl Fn(&Dialog) -> bool) {
        self.open.retain(|request, dialog| {
            let gone = gone(dialog);
            if gone {
                closed(step, request.clone());
            }
            !gone
        });
    }

    /// Closes the dialogs of this turn without an answer.
    pub fn close(&mut self, step: &mut Step, turn: &str) {
        self.close_where(step, |dialog| dialog.turn.as_deref() == Some(turn));
    }

    pub fn close_all(&mut self, step: &mut Step) {
        self.close_where(step, |_| true);
    }

    /// Cancels every dialog of this turn.
    pub fn cancel(&mut self, step: &mut Step, pipe: &mut Pipe, turn: &str) {
        let of_turn = |dialog: &Dialog| dialog.turn.as_deref() == Some(turn);
        for dialog in self.open.values().filter(|dialog| of_turn(dialog)) {
            cancelled(step, pipe, &dialog.to);
        }
        self.close(step, turn);
    }

    /// The turn has ended: its dialogs are forgotten without a word.
    pub fn over(&mut self, turn: &str) {
        self.open
            .retain(|_, dialog| dialog.turn.as_deref() != Some(turn));
    }

    /// Closes the dialogs without a turn that would have closed by themselves.
    pub fn handled(&mut self, step: &mut Step) {
        self.close_where(step, |dialog| {
            dialog.turn.is_none() && dialog.timeout.is_some()
        });
    }

    /// `Adapter::wake`: until the first of the timed dialogs has closed by itself.
    pub fn wait(&self) -> Option<Duration> {
        let shortest = self
            .open
            .values()
            .filter_map(|dialog| dialog.timeout)
            .min()?;
        Some(Duration::from_millis(shortest.saturating_add(MARGIN)))
    }

    pub fn woke(&mut self, step: &mut Step) {
        let Some(waited) = self.wait() else {
            return;
        };
        self.close_where(step, |dialog| {
            dialog
                .timeout
                .is_some_and(|timeout| Duration::from_millis(timeout) <= waited)
        });
    }
}
