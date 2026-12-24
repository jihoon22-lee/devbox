//! What the tool asks of the user, and the one reply each request gets.

use super::part::{Asked, Call, Remark};
use super::wire::{self, PermissionRequest, ToolCall};
use super::{Session, message};
use crate::adapter::{Event, ItemUpdate, Step, WriteKind};
use crate::model::text::{short_id, visible};
use crate::model::{
    ChatAnswer, ChatAsk, ChatChoice, ChatItemBody, ChatRequest, NoticeCode, PermissionAction,
    RequestState,
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Map, Value, json};
use std::mem::discriminant;

/// How many requests are open at once.
const MAX_REQUESTS: usize = 200;

/// The reply that was written.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Written {
    write: u64,
    refusal: bool,
}

/// A request that waits for the user.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Card {
    id: String,
    /// The tool's id of the request, as JSON.
    number: String,
    turn: String,
    /// The tool's id of the call, shortened.
    call: String,
    /// The option that allows. Kept only while the card shows everything.
    allow: Option<String>,
    refuse: Option<String>,
    answer: Option<Written>,
}

impl Card {
    fn refused(&self) -> bool {
        self.answer.is_some_and(|written| written.refusal)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Requests {
    /// In the order they came.
    open: Vec<Card>,
    last: u64,
    /// A refusal that ends the turn has arrived.
    refused: bool,
    /// The calls of the turn whose request was refused.
    refused_calls: Vec<String>,
}

impl Session {
    /// A `session/request_permission` of this conversation.
    pub(super) fn permission_request(
        &mut self,
        step: &mut Step,
        id: &RawValue,
        method: &str,
        params: Option<&RawValue>,
    ) {
        let number = id.get();
        // A button of the earlier card must not answer this one.
        if let Some(at) = self.card_of(number) {
            self.close_card(step, at);
        }
        if self.turn_refused() {
            self.cancel(step, number);
            return;
        }
        if !self.content(step) {
            self.refuse(step, id, method);
            return;
        }
        self.close_text(step);
        let PermissionRequest {
            call,
            unreadable,
            texts,
            allow,
            reject,
        } = wire::permission(params);
        let held = short_id(&call.id);
        if !held.is_empty() {
            self.call(step, call.clone());
        }
        if self.state.requests.open.len() >= MAX_REQUESTS {
            self.cancel(step, number);
            self.notice(step, NoticeCode::UnknownRequest, message(method));
            return;
        }
        let (ask, shown) = self.approval(&call, &texts);
        let allow = match allow.as_slice() {
            [Some(one)] if shown && !unreadable => Some(one.clone()),
            _ => None,
        };
        let refusal = if self.part.refusal_ends(Asked::Permission) {
            ChatChoice::RefuseAndStop
        } else {
            ChatChoice::Refuse
        };
        let mut answers = vec![refusal];
        if allow.is_some() {
            answers.insert(0, ChatChoice::AllowOnce);
        }
        self.state.requests.last += 1;
        let generation = self.state.open.generation;
        let request = format!("g{generation}-r{}", self.state.requests.last);
        let mut body = ChatItemBody::Request(ChatRequest {
            id: request.clone(),
            about: self.key_of(&held),
            ask,
            answers,
            complete: allow.is_some(),
            state: RequestState::Open,
        });
        body.bound();
        let complete = matches!(&body, ChatItemBody::Request(card) if card.complete);
        let turn = self.state.turns.turn.clone();
        self.state.requests.open.push(Card {
            id: request.clone(),
            number: number.to_owned(),
            turn: turn.clone().unwrap_or_default(),
            call: held,
            allow: allow.filter(|_| complete),
            refuse: reject,
            answer: None,
        });
        step.events.push(Event::Item(ItemUpdate {
            key: request,
            turn,
            open: true,
            body,
        }));
    }

    /// What the card asks, from this request alone, and whether that is all of it.
    fn approval(&self, call: &ToolCall, texts: &[String]) -> (ChatAsk, bool) {
        let empty = Map::new();
        let input = call.input.as_ref().unwrap_or(&empty);
        let mut action = PermissionAction::Tool;
        let mut subject = String::new();
        let mut folder = None;
        let mut files = Vec::new();
        let mut reason = Vec::new();
        let shown = if call.input.is_none() && call.diffs.is_empty() {
            let title = call.title.as_ref().or(call.name.as_ref());
            subject = title.map_or_else(String::new, |title| visible(title));
            false
        } else {
            let name = call.name.as_deref();
            let shaped = name.and_then(|name| self.shaped(name, call));
            let mut chosen = self.formed(name, call.title.as_deref(), call, false);
            // A tool's input that no form of its own shows is written out whole. A plan says
            // less than its input.
            let own = shaped.as_ref().map(discriminant);
            let plan = matches!(chosen, Call::Plan(_));
            let whole =
                plan || (matches!(chosen, Call::Tool { .. }) && own != Some(discriminant(&chosen)));
            if plan {
                chosen = Call::Tool {
                    name: name.or(call.title.as_deref()).unwrap_or_default().into(),
                    server: None,
                    input: Value::Object(input.clone()),
                };
            }
            if !whole {
                reason = self.remarks(name.unwrap_or_default(), input, own, &chosen);
            }
            match chosen {
                Call::Files(changes) => {
                    action = PermissionAction::Files;
                    files = self.files(changes, visible);
                    true
                }
                chosen => match self.item_body(chosen) {
                    ChatItemBody::Command {
                        command,
                        folder: place,
                        ..
                    } => {
                        action = PermissionAction::Command;
                        folder = place;
                        subject = command;
                        !subject.is_empty()
                    }
                    ChatItemBody::Tool {
                        name,
                        server,
                        input,
                        ..
                    } => {
                        let named = !name.is_empty();
                        subject = match server {
                            Some(server) => format!("{server} · {name}"),
                            None => name,
                        };
                        if !input.is_empty() {
                            subject = format!("{subject}\n{input}");
                        }
                        named
                    }
                    _ => false,
                },
            }
        };
        reason.extend(texts.iter().map(|text| visible(text)));
        let reason = reason.join("\n");
        let ask = ChatAsk::Permission {
            action,
            subject,
            folder,
            files,
            reason: (!reason.is_empty()).then_some(reason),
        };
        (ask, shown)
    }

    /// A line for each input field the body does not show in its own place. `own` = the kind of
    /// the form the tool's own part gives this call.
    fn remarks(
        &self,
        name: &str,
        input: &Map<String, Value>,
        own: Option<std::mem::Discriminant<Call>>,
        chosen: &Call,
    ) -> Vec<String> {
        // The part says `Shown` of the fields of its own form, which may not be what is shown.
        let as_formed = own == Some(discriminant(chosen));
        let unnamed_command = own.is_none() && matches!(chosen, Call::Command { .. });
        let fields = input.iter();
        fields
            .filter(|(field, value)| !self.part.idle(field) && **value != Value::Bool(false))
            .filter_map(|(field, value)| {
                let listed = || {
                    let value = value
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_owned);
                    Some(visible(&format!("{field}: {value}")))
                };
                match self.part.remark(name, field, value) {
                    Remark::Words(words) => Some(words.to_owned()),
                    Remark::Shown if as_formed => None,
                    _ if unnamed_command && field == "command" => None,
                    Remark::Shown | Remark::Listed => listed(),
                }
            })
            .collect()
    }

    pub(super) fn answer(&mut self, step: &mut Step, request: String, answer: &ChatAnswer) {
        let cards = &self.state.requests.open;
        let Some(at) = cards.iter().position(|card| card.id == request) else {
            step.events.push(Event::RequestClosed { request });
            return;
        };
        let card = &cards[at];
        if card.answer.is_some() {
            return;
        }
        let (outcome, refusal) = match answer {
            ChatAnswer::Choice {
                choice: ChatChoice::AllowOnce,
            } => (card.allow.as_ref().map(selected), false),
            ChatAnswer::Choice {
                choice: ChatChoice::Refuse | ChatChoice::RefuseAndStop,
            } => {
                let cancelled = || json!({"outcome": "cancelled"});
                (
                    Some(card.refuse.as_ref().map_or_else(cancelled, selected)),
                    true,
                )
            }
            _ => (None, false),
        };
        let Some(outcome) = outcome else {
            step.events.push(Event::AnswerFailed { request });
            return;
        };
        let line = wire::result(&card.number, &json!({"outcome": outcome}));
        self.state
            .writes
            .push(step, WriteKind::Answer(request), line);
        let write = step.writes.last().map_or(0, |write| write.id);
        self.state.requests.open[at].answer = Some(Written { write, refusal });
    }

    /// The reply written as `write` arrived: neither tool says that a request is over.
    pub(super) fn answer_wrote(&mut self, step: &mut Step, write: u64) {
        let Some(at) = self.card_written(write) else {
            return;
        };
        let card = self.close_card(step, at);
        if !card.refused() || !self.part.refusal_ends(Asked::Permission) {
            return;
        }
        // The tool drops the others of the turn without a word.
        while let Some(at) = self
            .state
            .requests
            .open
            .iter()
            .position(|other| other.turn == card.turn)
        {
            let other = &self.state.requests.open[at];
            if other.answer.is_none() {
                let number = other.number.clone();
                self.cancel(step, &number);
            }
            self.close_card(step, at);
        }
    }

    /// The reply written as `write` did not arrive: the card was never answered. `false` when
    /// its card is closed, and then nothing is to be said.
    pub(super) fn answer_lost(&mut self, write: u64) -> bool {
        let at = self.card_written(write);
        if let Some(at) = at {
            self.state.requests.open[at].answer = None;
        }
        at.is_some()
    }

    /// `$/cancel_request`: the protocol wants a reply all the same.
    pub(super) fn withdrawn(&mut self, step: &mut Step, id: &RawValue) {
        let Some(at) = self.card_of(id.get()) else {
            return;
        };
        if self.state.requests.open[at].answer.is_none() {
            self.cancel(step, id.get());
        }
        self.close_card(step, at);
    }

    fn card_of(&self, number: &str) -> Option<usize> {
        let mut cards = self.state.requests.open.iter();
        cards.position(|card| card.number == number)
    }

    fn card_written(&self, write: u64) -> Option<usize> {
        let mut cards = self.state.requests.open.iter();
        cards.position(|card| card.answer.is_some_and(|written| written.write == write))
    }

    fn close_card(&mut self, step: &mut Step, at: usize) -> Card {
        let card = self.state.requests.open.remove(at);
        // A written refusal counts, also before it is known to have arrived.
        if card.refused() {
            self.state.requests.refused_calls.push(card.call.clone());
            self.state.requests.refused |= self.part.refusal_ends(Asked::Permission);
        }
        step.events.push(Event::RequestClosed {
            request: card.id.clone(),
        });
        card
    }

    fn cancel(&mut self, step: &mut Step, number: &str) {
        let outcome = json!({"outcome": {"outcome": "cancelled"}});
        self.tell(step, wire::result(number, &outcome));
    }

    /// The open turn has a refusal that ends it.
    pub(super) fn turn_refused(&self) -> bool {
        let requests = &self.state.requests;
        let written = requests.open.iter().any(Card::refused);
        self.state.turns.turn.is_some()
            && (requests.refused || written && self.part.refusal_ends(Asked::Permission))
    }

    pub(super) fn call_refused(&self, call: &str) -> bool {
        let requests = &self.state.requests;
        let mut written = requests.open.iter().filter(|card| card.refused());
        !call.is_empty()
            && (requests.refused_calls.iter().any(|refused| refused == call)
                || written.any(|card| card.call == call))
    }

    /// The end of a turn leaves no request, and nothing is written for it.
    pub(super) fn end_requests(&mut self, step: &mut Step) {
        for card in std::mem::take(&mut self.state.requests.open) {
            step.events.push(Event::RequestClosed { request: card.id });
        }
        self.state.requests.refused = false;
        self.state.requests.refused_calls.clear();
    }
}

fn selected(option: &String) -> Value {
    json!({"outcome": "selected", "optionId": option})
}
