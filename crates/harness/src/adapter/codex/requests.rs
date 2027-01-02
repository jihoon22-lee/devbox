//! Codex's requests as cards, and the answers in its words.
//!
//! An answer allows only what the card showed completely: what is missing, cut or of a shape this
//! adapter does not know leaves only the refusals.

mod cards;

pub(super) use cards::{Changes, shown_changes};

use super::{Session, message};
use crate::adapter::{Event, ItemUpdate, Step, WriteKind};
use crate::model::text::short_id;
use crate::model::{
    ChatAnswer, ChatAsk, ChatChoice, ChatItemBody, ChatRequest, FieldAnswer, NoticeCode,
    NoticeLevel, PermissionAction, RequestState,
};
use cards::{Card, access, command, elicitation, optional, questions};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Map, Number, Value, json};

/// Says on the card that a subagent asks, before what it says itself.
fn marked(said: Option<String>, subagent: bool) -> Option<String> {
    const MARK: &str = "하위 에이전트의 요청입니다.";
    match said.filter(|text| !text.is_empty()) {
        Some(text) if subagent => Some(format!("{MARK}\n{text}")),
        None if subagent => Some(MARK.into()),
        said => said,
    }
}

/// The longest string id of a request that gets a card.
const MAX_ID: usize = 256;
/// What "for this chat" covers, as it was tried: the identical command, the same file.
const SAME_COMMAND: &str = "계속 허용하면 똑같은 명령을 다시 묻지 않습니다.";
const SAME_FILE: &str = "계속 허용하면 같은 파일의 변경을 다시 묻지 않습니다.";

/// A request that Codex has not said it is done with.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Asked {
    /// Codex's id as JSON, to give back as it came.
    id: String,
    reply: Reply,
    /// The answers the card offers.
    offered: Vec<ChatChoice>,
    complete: bool,
    pub(super) answered: bool,
}

/// What it takes to answer.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Reply {
    Command,
    /// With what the card is made of again when the changes change.
    Files {
        about: Option<String>,
        turn: Option<String>,
        reason: Option<String>,
        /// Something of the request itself is not on the card.
        #[serde(default)]
        short: bool,
    },
    /// The permissions asked for, as JSON.
    Permissions(String),
    /// The approval of an MCP tool.
    Tool,
    Form(Vec<Slot>),
    Url,
    Questions(Vec<String>),
    /// Matches no answer.
    #[default]
    Unknown,
}

/// A field of a form: what its values are sent back as.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Slot {
    name: String,
    shape: Shape,
    /// The empty text is one of its options.
    blank: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Shape {
    #[default]
    Text,
    Number,
    Flag,
    Many,
}

/// The values of a form as the types its schema asked for.
fn content(slots: &[Slot], given: &[FieldAnswer]) -> Option<Value> {
    let mut content = Map::new();
    for answer in given {
        let slot = slots.iter().find(|slot| slot.name == answer.name)?;
        let values = &answer.values;
        if values.is_empty() || !slot.blank && values.iter().all(String::is_empty) {
            continue;
        }
        let value = match (slot.shape, values.as_slice()) {
            (Shape::Many, many) => json!(many),
            (Shape::Text, [one]) => json!(one),
            (Shape::Number, [one]) => Value::Number(serde_json::from_str::<Number>(one).ok()?),
            (Shape::Flag, [one]) => Value::Bool(one.parse().ok()?),
            _ => return None,
        };
        content.insert(slot.name.clone(), value);
    }
    Some(Value::Object(content))
}

impl Asked {
    /// The `result` for Codex. `None` for an answer the card did not offer: a refusal is always
    /// taken.
    fn result(&self, answer: &ChatAnswer) -> Option<Value> {
        let declined = || json!({"action": "decline", "content": null, "_meta": null});
        let accepted =
            |content: Value| json!({"action": "accept", "content": content, "_meta": null});
        match answer {
            ChatAnswer::Choice { choice } => {
                let allows = !matches!(choice, ChatChoice::Refuse | ChatChoice::RefuseAndStop);
                if allows && !self.offered.contains(choice) {
                    return None;
                }
                Some(match &self.reply {
                    Reply::Command | Reply::Files { .. } => {
                        let decision = match choice {
                            ChatChoice::AllowOnce => "accept",
                            ChatChoice::AllowChat => "acceptForSession",
                            ChatChoice::Refuse => "decline",
                            ChatChoice::RefuseAndStop => "cancel",
                            ChatChoice::Accept => return None,
                        };
                        json!({"decision": decision})
                    }
                    Reply::Permissions(asked) if allows => {
                        let asked: Value = serde_json::from_str(asked).ok()?;
                        json!({"permissions": asked, "scope": "turn"})
                    }
                    Reply::Permissions(_) => json!({"permissions": {}, "scope": "turn"}),
                    Reply::Tool | Reply::Form(_) if allows => accepted(json!({})),
                    Reply::Url if allows => accepted(Value::Null),
                    Reply::Tool | Reply::Form(_) | Reply::Url => declined(),
                    Reply::Questions(_) => json!({"answers": {}}),
                    // An elicitation of a mode this adapter does not know.
                    Reply::Unknown => declined(),
                })
            }
            ChatAnswer::Fields { fields } if self.complete => match &self.reply {
                Reply::Form(slots) if !slots.is_empty() => Some(accepted(content(slots, fields)?)),
                Reply::Questions(names) => {
                    let mut answers = Map::new();
                    for answer in fields {
                        if !names.contains(&answer.name) {
                            return None;
                        }
                        if !answer.values.is_empty() {
                            let values = json!({"answers": answer.values});
                            answers.insert(answer.name.clone(), values);
                        }
                    }
                    Some(json!({"answers": answers}))
                }
                _ => None,
            },
            ChatAnswer::Fields { .. } => None,
        }
    }
}

fn offers_chat(body: &ChatItemBody) -> bool {
    matches!(body, ChatItemBody::Request(request)
        if request.answers.contains(&ChatChoice::AllowChat))
}

/// Says what "for this chat" covers. Where that no longer fits, the choice is not offered: it is
/// never there without its line, nor the line without it.
fn with_line(mut body: ChatItemBody, line: &str) -> ChatItemBody {
    let mut said_so = body.clone();
    if let ChatItemBody::Request(request) = &mut said_so
        && let ChatAsk::Permission { reason, .. } = &mut request.ask
    {
        *reason = Some(match reason.take() {
            Some(said) => format!("{said}\n{line}"),
            None => line.to_owned(),
        });
    }
    said_so.bound();
    if offers_chat(&said_so) {
        return said_so;
    }
    if let ChatItemBody::Request(request) = &mut body {
        request
            .answers
            .retain(|choice| *choice != ChatChoice::AllowChat);
    }
    body
}

impl Session {
    /// A request of Codex. Its ids are its own and may equal ours.
    pub(super) fn server_request(
        &mut self,
        step: &mut Step,
        id: &RawValue,
        method: &str,
        params: Option<&RawValue>,
    ) {
        let Ok(id) = serde_json::from_str::<Value>(id.get()) else {
            return;
        };
        let params: Value = params
            .and_then(|params| serde_json::from_str(params.get()).ok())
            .unwrap_or_default();
        let generation = self.0.open.generation;
        let key = match &id {
            Value::String(id) => format!("g{generation}-{}", short_id(id)),
            id => format!("g{generation}-{}", short_id(&id.to_string())),
        };
        // The id is kept to answer with, so only one of a sensible size gets a card.
        let usable = match &id {
            Value::Number(id) => id.is_i64() || id.is_u64(),
            Value::String(id) => id.len() <= MAX_ID,
            _ => false,
        };
        // A subagent asks from a thread of its own, whose items are not kept.
        let thread = params["threadId"].as_str();
        let ours = thread == self.0.thread.as_deref();
        let subagent = thread.is_some() && !ours;
        let turn = params["turnId"].as_str().filter(|_| ours).map(short_id);
        let item = params["itemId"].as_str().zip(turn.as_ref());
        let item = item.map(|(item, turn)| format!("{turn}/{}", short_id(item)));
        if let Some(named) = params["turnId"].as_str().filter(|_| ours) {
            self.live_turn(step, named);
        }

        let card = match method {
            _ if !usable => {
                self.decline_unknown(step, &id, &key, turn, method);
                return;
            }
            "item/commandExecution/requestApproval" => command(&params, item),
            "item/fileChange/requestApproval" => {
                let reason = optional(&params["reason"]);
                let reply = Reply::Files {
                    about: item,
                    turn: turn.clone(),
                    // Writing below a whole folder for the rest of the conversation was not
                    // tried.
                    short: reason.is_err() || !params["grantRoot"].is_null(),
                    reason: marked(reason.unwrap_or_default(), subagent),
                };
                self.files_card(step, key, id.to_string(), reply);
                return;
            }
            "item/permissions/requestApproval" => access(&params),
            "mcpServer/elicitation/request" => elicitation(&params),
            "item/tool/requestUserInput" => questions(&params),
            _ => {
                self.decline_unknown(step, &id, &key, turn, method);
                return;
            }
        };
        let mut card = card;
        match &mut card.ask {
            ChatAsk::Permission { reason, .. } => *reason = marked(reason.take(), subagent),
            ChatAsk::Question { text, .. } if subagent => {
                *text = marked(Some(std::mem::take(text)), true).unwrap_or_default();
            }
            ChatAsk::Question { .. } => {}
        }
        self.card(step, key, id.to_string(), turn, card);
    }

    /// Answers with an error and says which method was asked for.
    fn decline_unknown(
        &mut self,
        step: &mut Step,
        id: &Value,
        key: &str,
        turn: Option<String>,
        method: &str,
    ) {
        let error = json!({"code": -32601, "message": "Not supported"});
        self.tell(step, json!({"id": id, "error": error}).to_string());
        let generation = self.0.open.generation;
        step.events.push(Event::Item(ItemUpdate {
            key: format!("g{generation}/request/{key}"),
            turn,
            open: false,
            body: ChatItemBody::Notice {
                level: NoticeLevel::Warning,
                code: NoticeCode::UnknownRequest,
                text: message(method),
            },
        }));
    }

    fn card(&mut self, step: &mut Step, key: String, id: String, turn: Option<String>, card: Card) {
        let mut body = ChatItemBody::Request(Box::new(ChatRequest {
            id: key.clone(),
            requester: None,
            about: card.about,
            ask: card.ask,
            answers: card.answers,
            options: Vec::new(),
            complete: card.complete,
            state: RequestState::Open,
        }));
        body.bound();
        let offers = offers_chat(&body);
        let ChatItemBody::Request(request) = &body else {
            return;
        };
        let mut reply = card.reply;
        match (&mut reply, &request.ask) {
            // Cut here, it must not pass for whole when the card is made again.
            (Reply::Files { reason, short, .. }, ChatAsk::Permission { reason: kept, .. }) => {
                *short |= reason != kept;
                reason.clone_from(kept);
            }
            // A card that can only be refused needs nothing to answer with.
            (Reply::Permissions(asked), _) if !request.complete => asked.clear(),
            (Reply::Form(slots), _) if !request.complete => slots.clear(),
            (Reply::Questions(names), _) if !request.complete => names.clear(),
            _ => {}
        }
        // Added after the tool's own reason was kept, so it is not kept twice. A second cut
        // takes from the middle, so the line stays.
        let covers = match &reply {
            Reply::Command => Some(SAME_COMMAND),
            Reply::Files { .. } => Some(SAME_FILE),
            _ => None,
        };
        if let Some(line) = covers.filter(|_| offers) {
            body = with_line(body, line);
        }
        let ChatItemBody::Request(request) = &body else {
            return;
        };
        let asked = Asked {
            id,
            reply,
            offered: request.answers.clone(),
            complete: request.complete,
            answered: false,
        };
        self.0.requests.insert(key.clone(), asked);
        step.events.push(Event::Item(ItemUpdate {
            key,
            turn,
            open: true,
            body,
        }));
    }

    /// The request names only the item, whose changes came before.
    fn files_card(&mut self, step: &mut Step, key: String, id: String, reply: Reply) {
        let Reply::Files {
            about,
            turn,
            reason,
            short,
        } = reply.clone()
        else {
            return;
        };
        let changes = about.as_ref().and_then(|key| {
            let item = self.0.items.get(key)?;
            item.changes.clone()
        });
        let changes = changes.unwrap_or_default();
        let card = Card {
            about,
            ask: ChatAsk::Permission {
                action: PermissionAction::Files,
                subject: String::new(),
                folder: None,
                files: changes.files,
                reason,
            },
            answers: vec![
                ChatChoice::AllowOnce,
                ChatChoice::AllowChat,
                ChatChoice::Refuse,
                ChatChoice::RefuseAndStop,
            ],
            complete: changes.whole && !short,
            reply,
        };
        self.card(step, key, id, turn, card);
    }

    /// The request of an item whose changes changed is shown again, so that an answer to the old
    /// card is turned down.
    pub(super) fn ask_again(&mut self, step: &mut Step, item: &str) {
        let open: Vec<(String, String, Reply)> = self
            .0
            .requests
            .iter()
            .filter(|(_, asked)| !asked.answered)
            .filter(|(_, asked)| {
                matches!(&asked.reply, Reply::Files { about: Some(about), .. } if about == item)
            })
            .map(|(key, asked)| (key.clone(), asked.id.clone(), asked.reply.clone()))
            .collect();
        for (key, id, reply) in open {
            self.files_card(step, key, id, reply);
        }
    }

    /// The answer did not arrive, so the request is open again, with what holds now: the
    /// changes of its item may have changed meanwhile.
    pub(super) fn answer_failed(&mut self, step: &mut Step, request: &str) {
        let Some(asked) = self.0.requests.get_mut(request) else {
            return;
        };
        asked.answered = false;
        let (id, reply) = (asked.id.clone(), asked.reply.clone());
        self.files_card(step, request.to_owned(), id, reply);
    }

    pub(super) fn answer(&mut self, step: &mut Step, request: String, answer: &ChatAnswer) {
        let closing = self.0.closing;
        // A closed or already answered request gets nothing more.
        let Some(asked) = self.0.requests.get_mut(&request).filter(|a| !a.answered) else {
            return;
        };
        let result = asked.result(answer).filter(|_| !closing);
        let id = serde_json::from_str::<Value>(&asked.id);
        let (Some(result), Ok(id)) = (result, id) else {
            step.events.push(Event::AnswerFailed { request });
            return;
        };
        asked.answered = true;
        let line = json!({"id": id, "result": result}).to_string();
        // Not `tell`: the line holds what the user typed and must not be kept.
        self.0.writes.push(step, WriteKind::Answer(request), line);
    }

    /// `serverRequest/resolved`: only Codex says that a request is over.
    pub(super) fn resolved(&mut self, step: &mut Step, params: &RawValue) {
        let Ok(params) = serde_json::from_str::<Value>(params.get()) else {
            return;
        };
        let id = params["requestId"].to_string();
        let found = self.0.requests.iter().find(|(_, asked)| asked.id == id);
        let Some(request) = found.map(|(key, _)| key.clone()) else {
            return;
        };
        self.0.requests.remove(&request);
        self.0.writes.closed(&request);
        step.events.push(Event::RequestClosed { request });
    }
}
