//! What a tool or an extension asks the user while it waits, and the way back.

use super::pipe::Pipe;
use super::talk::Talk;
use crate::adapter::{Event, ItemUpdate, Step};
use crate::model::text::visible;
use crate::model::{
    ChatAnswer, ChatAsk, ChatChoice, ChatField, ChatItemBody, ChatRequest, FieldAnswer, FieldKind,
    FieldOption, NoticeCode, NoticeLevel, RequestState,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::time::Duration;

/// The one field of a card.
const FIELD: &str = "value";
/// How long after its time a dialog is taken to have closed by itself.
const MARGIN: u64 = 1000;
pub const UNREAD: &str = "Devbox가 질문 전체를 읽지 못했습니다.";

/// `extension_ui_request`, as far as it is read.
#[derive(Debug, Default, Deserialize)]
#[serde(from = "Map<String, Value>")]
pub struct Asked {
    pub id: String,
    pub method: String,
    pub title: String,
    pub message: String,
    pub placeholder: String,
    pub prefill: Option<String>,
    pub options: Vec<Value>,
    pub timeout: Option<u64>,
    pub notify_type: String,
    /// Said by omp of an approval; an extension may say it too.
    pub approval: bool,
    pub tool_call_id: String,
    /// Of a tool that a command or code called.
    pub parent_tool_call_id: String,
    pub plan_file_path: String,
    /// The dialog a `cancel` takes back.
    pub target_id: String,
    pub option_details: Vec<OptionDetail>,
    pub secret: bool,
    /// Of a `form` of omp.
    pub html: String,
    /// A part of the question is there in a shape that cannot be read.
    pub unread: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct OptionDetail {
    pub description: String,
}

/// A field that is not there or is null is not one that could not be read.
impl From<Map<String, Value>> for Asked {
    fn from(mut line: Map<String, Value>) -> Self {
        let mut unread = false;
        let mut text = |line: &mut Map<String, Value>, name: &str| match line.remove(name) {
            Some(Value::String(text)) => Some(text),
            Some(Value::Null) | None => None,
            Some(_) => {
                unread = true;
                None
            }
        };
        let id = text(&mut line, "id");
        let method = text(&mut line, "method");
        let title = text(&mut line, "title");
        let message = text(&mut line, "message");
        let placeholder = text(&mut line, "placeholder");
        let prefill = text(&mut line, "prefill");
        let notify_type = text(&mut line, "notifyType");
        let tool_call_id = text(&mut line, "toolCallId");
        let parent_tool_call_id = text(&mut line, "parentToolCallId");
        let plan_file_path = text(&mut line, "planFilePath");
        let target_id = text(&mut line, "targetId");
        let html = text(&mut line, "html");
        let mut list = |line: &mut Map<String, Value>, name: &str| match line.remove(name) {
            Some(Value::Array(list)) => list,
            Some(Value::Null) | None => Vec::new(),
            Some(_) => {
                unread = true;
                Vec::new()
            }
        };
        let options = list(&mut line, "options");
        let details = list(&mut line, "optionDetails");
        let mut flag = |line: &mut Map<String, Value>, name: &str| match line.remove(name) {
            Some(Value::Bool(flag)) => flag,
            Some(Value::Null) | None => false,
            Some(_) => {
                unread = true;
                false
            }
        };
        let approval = flag(&mut line, "approval");
        let secret = flag(&mut line, "secret");
        let option_details = details
            .into_iter()
            .map(|detail| {
                serde_json::from_value(detail).unwrap_or_else(|_| {
                    unread = true;
                    OptionDetail::default()
                })
            })
            .collect();
        Self {
            id: id.unwrap_or_default(),
            method: method.unwrap_or_default(),
            title: title.unwrap_or_default(),
            message: message.unwrap_or_default(),
            placeholder: placeholder.unwrap_or_default(),
            prefill,
            options,
            timeout: line.get("timeout").and_then(Value::as_u64),
            notify_type: notify_type.unwrap_or_default(),
            approval,
            tool_call_id: tool_call_id.unwrap_or_default(),
            parent_tool_call_id: parent_tool_call_id.unwrap_or_default(),
            plan_file_path: plan_file_path.unwrap_or_default(),
            target_id: target_id.unwrap_or_default(),
            option_details,
            secret,
            html: html.unwrap_or_default(),
            unread,
        }
    }
}

/// How one field of a form goes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Given {
    One,
    List,
    Number,
    Flag,
}

/// How the answer of a dialog is written.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Reply {
    #[default]
    Value,
    Confirm,
    /// An approval of omp. Each holds the option that says the answer; an answer without one is
    /// not offered.
    Approval {
        /// `short_id(toolCallId)`. Empty for a call made inside another or not known.
        call: String,
        tool: String,
        once: Option<String>,
        chat: Option<String>,
        refuse: Option<String>,
    },
    /// A form of omp: the names of its fields and their shapes, in the order of the card. None
    /// when the form can only be refused.
    Form {
        fields: Vec<(String, Given)>,
    },
}

impl Reply {
    /// What an answer to an approval comes to: what is not offered refuses.
    pub fn picks(&self, answer: &ChatAnswer) -> ChatChoice {
        let Reply::Approval { once, chat, .. } = self else {
            return ChatChoice::Refuse;
        };
        match answer {
            ChatAnswer::Choice {
                choice: ChatChoice::AllowOnce,
            } if once.is_some() => ChatChoice::AllowOnce,
            ChatAnswer::Choice {
                choice: ChatChoice::AllowChat,
            } if chat.is_some() => ChatChoice::AllowChat,
            _ => ChatChoice::Refuse,
        }
    }

    /// Takes away what a card that lost something on its way can no longer allow.
    fn narrow(&mut self, request: &ChatRequest) {
        match self {
            Reply::Approval { once, chat, .. } => {
                if !request.answers.contains(&ChatChoice::AllowOnce) {
                    *once = None;
                }
                if !request.answers.contains(&ChatChoice::AllowChat) {
                    *chat = None;
                }
            }
            Reply::Form { fields } if !request.complete => fields.clear(),
            _ => {}
        }
    }
}

pub struct Card {
    pub ask: ChatAsk,
    pub answers: Vec<ChatChoice>,
    pub complete: bool,
    pub reply: Reply,
    /// The key of the item it is about.
    pub about: Option<String>,
    /// It may stay open longer than the turn: its item has none.
    pub loose: bool,
}

/// `data` of a form. A field without a value is left out.
fn data(fields: &[(String, Given)], given: &[FieldAnswer]) -> Map<String, Value> {
    let mut data = Map::new();
    for (name, shape) in fields {
        let answered = given.iter().find(|answer| &answer.name == name);
        let values = answered.map_or(&[][..], |answer| &answer.values);
        let Some(first) = values.iter().find(|value| !value.is_empty()) else {
            continue;
        };
        let value = match shape {
            Given::One => Some(json!(first)),
            Given::List => {
                let mut once: Vec<&String> = Vec::new();
                for value in values {
                    if !once.contains(&value) {
                        once.push(value);
                    }
                }
                Some(json!(once))
            }
            Given::Number => serde_json::from_str::<serde_json::Number>(first)
                .ok()
                .map(Value::Number),
            Given::Flag => first.parse::<bool>().ok().map(Value::Bool),
        };
        if let Some(value) = value {
            data.insert(name.clone(), value);
        }
    }
    data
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
    let mut complete = !asked.unread;
    let mut answers = vec![ChatChoice::Refuse];
    let mut reply = Reply::Value;
    let (mut text, fields) = match asked.method.as_str() {
        "select" => {
            let described = |at: usize| {
                let detail = asked.option_details.get(at)?;
                Some(visible(&detail.description)).filter(|said| !said.is_empty())
            };
            let options: Vec<FieldOption> = asked
                .options
                .iter()
                .enumerate()
                .filter_map(|(at, value)| {
                    let value = value.as_str()?;
                    Some(FieldOption {
                        value: value.into(),
                        label: visible(value),
                        description: described(at),
                    })
                })
                .collect();
            complete &= options.len() == asked.options.len();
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
            // A preset goes back as it is, so one the user cannot see whole cannot be sent.
            let hidden = |text: &String| {
                let plain = text.replace("\r\n", "\n");
                visible(&plain) != plain
            };
            complete &= !asked.prefill.as_ref().is_some_and(hidden);
            let filled = ChatField {
                // Goes back to the tool as it is, like the value of an option.
                preset: asked.prefill.iter().cloned().collect(),
                ..field("답", FieldKind::Text)
            };
            (lines(&[title]), vec![filled])
        }
        _ => return None,
    };
    let mut fields = fields;
    for field in &mut fields {
        field.secret = asked.secret;
    }
    if !asked.plan_file_path.is_empty() {
        let file = visible(&asked.plan_file_path);
        text = format!("{text}\n계획 파일: {file}");
    }
    // Only refusing is left, and the card says why.
    if !complete {
        text = [text.as_str(), UNREAD].join("\n").trim_start().to_owned();
    }
    Some(Card {
        ask: ChatAsk::Question { text, fields },
        answers,
        complete,
        reply,
        about: None,
        loose: false,
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Dialog {
    /// The tool's own id.
    to: String,
    turn: Option<String>,
    /// A turn whose start was found after the dialog came: its stop cancels this one too.
    found: Option<String>,
    /// The write of the user's last answer.
    answer: Option<u64>,
    /// In milliseconds. The tool goes on by itself after it and does not say so.
    timeout: Option<u64>,
    reply: Reply,
}

impl Dialog {
    fn of(&self, turn: &str) -> bool {
        self.turn.as_deref() == Some(turn) || self.found.as_deref() == Some(turn)
    }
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
        // The stop is there: nothing more is asked of the user. But a command that goes on in
        // the background, which a stop does not reach, asks with the id of its caller.
        let stopped = talk.turn.as_ref().is_some_and(|turn| turn.abort_written);
        if stopped && asked.parent_tool_call_id.is_empty() {
            return cancelled(step, pipe, &asked.id);
        }
        let request = talk.request_id(&asked.id);
        let open_turn = talk.turn.as_ref().filter(|_| !card.loose);
        let turn = open_turn.map(|turn| turn.id.clone());
        let mut reply = card.reply;
        let mut body = ChatItemBody::Request(ChatRequest {
            id: request.clone(),
            about: card.about,
            ask: card.ask,
            answers: card.answers,
            complete: card.complete,
            state: RequestState::Open,
        });
        body.bound();
        if let ChatItemBody::Request(request) = &body {
            reply.narrow(request);
        }
        step.events.push(Event::Item(ItemUpdate {
            key: request.clone(),
            turn: turn.clone(),
            open: true,
            body,
        }));
        let dialog = Dialog {
            to: asked.id.clone(),
            turn,
            found: None,
            answer: None,
            timeout: asked.timeout,
            reply,
        };
        self.open.insert(request, dialog);
    }

    pub fn answer(
        &mut self,
        step: &mut Step,
        pipe: &mut Pipe,
        talk: &Talk,
        request: &str,
        answer: &ChatAnswer,
    ) {
        let Some(dialog) = self.open.get_mut(request) else {
            return closed(step, request.to_owned());
        };
        // One answer at a time.
        if dialog.answer.is_some_and(|write| pipe.writing(write)) {
            return;
        }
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
            (
                reply @ Reply::Approval {
                    once, chat, refuse, ..
                },
                answer,
            ) => {
                let value = match reply.picks(answer) {
                    ChatChoice::AllowOnce => once,
                    ChatChoice::AllowChat => chat,
                    _ => refuse,
                };
                match value {
                    Some(value) => json!({"value": value}),
                    None => json!({"cancelled": true}),
                }
            }
            (Reply::Form { fields }, ChatAnswer::Fields { fields: given })
                if !fields.is_empty() =>
            {
                json!({"data": data(fields, given)})
            }
            (Reply::Form { .. }, _) => json!({"cancelled": true}),
        };
        let of = dialog.turn.as_ref().or(dialog.found.as_ref());
        if talk.turns_down(of, answer, &fields) {
            let request = request.to_owned();
            step.events.push(Event::AnswerFailed { request });
            return;
        }
        pipe.reply(step, Some(request), &dialog.to, fields);
        dialog.answer = step.writes.last().map(|write| write.id);
    }

    /// The answer has reached the tool.
    pub fn wrote(&mut self, step: &mut Step, request: &str) {
        self.open.remove(request);
        closed(step, request.to_owned());
    }

    pub fn is_open(&self, request: &str) -> bool {
        self.open.contains_key(request)
    }

    /// How the answer of this open request is written.
    pub fn reply(&self, request: &str) -> Option<&Reply> {
        Some(&self.open.get(request)?.reply)
    }

    /// The tool has taken back one of its dialogs (`cancel`). Nothing when it is not open.
    pub fn withdrawn(&mut self, step: &mut Step, target: &str) {
        self.close_where(step, |dialog| dialog.to == target);
    }

    /// The start of `turn` was found late: the dialogs without a turn may be its own.
    pub fn found(&mut self, turn: &str) {
        for dialog in self.open.values_mut() {
            if dialog.turn.is_none() {
                dialog.found = Some(turn.to_owned());
            }
        }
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
        self.close_where(step, |dialog| dialog.of(turn));
    }

    pub fn close_all(&mut self, step: &mut Step) {
        self.close_where(step, |_| true);
    }

    /// Cancels every dialog of this turn.
    pub fn cancel(&mut self, step: &mut Step, pipe: &mut Pipe, turn: &str) {
        for dialog in self.open.values().filter(|dialog| dialog.of(turn)) {
            cancelled(step, pipe, &dialog.to);
        }
        self.close(step, turn);
    }

    /// The turn has ended: its dialogs are forgotten without a word, except where an answer is
    /// on its way, which has to end.
    pub fn over(&mut self, step: &mut Step, pipe: &Pipe, turn: &str) {
        self.open.retain(|request, dialog| {
            let over = dialog.turn.as_deref() == Some(turn);
            if over && dialog.answer.is_some_and(|write| pipe.writing(write)) {
                closed(step, request.clone());
            }
            !over
        });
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
