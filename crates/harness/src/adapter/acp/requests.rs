//! What the tool asks of the user, and the one reply each request gets.

use super::form::{self, Slot};
use super::part::Asked;
use super::wire::{self, FormRequest, PermissionRequest};
use super::{Session, message};
use crate::adapter::{Event, ItemUpdate, Step, WriteKind};
use crate::model::text::{short_id, visible};
use crate::model::{
    ChatAnswer, ChatAsk, ChatChoice, ChatItemBody, ChatRequest, NoticeCode, RequestState,
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Map, Value, json};

/// How many requests are open at once.
const MAX_REQUESTS: usize = 200;

enum UserRequest {
    Approval(Box<PermissionRequest>),
    Question(FormRequest),
}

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
    ask: Kind,
    answer: Option<Written>,
}

/// What it takes to answer. What allows or accepts is kept only while the card shows everything.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Kind {
    Permission {
        #[serde(default)]
        allow: Option<String>,
        #[serde(default)]
        refuse: Option<String>,
    },
    Question {
        #[serde(default)]
        fields: Option<Vec<Slot>>,
    },
}

impl Default for Kind {
    fn default() -> Self {
        Self::Permission {
            allow: None,
            refuse: None,
        }
    }
}

impl Card {
    fn refused(&self) -> bool {
        self.answer.is_some_and(|written| written.refusal)
    }

    fn asked(&self) -> Asked {
        match self.ask {
            Kind::Permission { .. } => Asked::Permission,
            Kind::Question { .. } => Asked::Question,
        }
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
    /// A request of this conversation that asks the user: an approval or a question.
    pub(super) fn user_request(
        &mut self,
        step: &mut Step,
        id: &RawValue,
        method: &str,
        params: Option<&RawValue>,
    ) {
        let request = if method == wire::ELICITATION {
            let Some(form) = wire::form(params) else {
                self.refuse(step, id, method);
                return;
            };
            UserRequest::Question(form)
        } else {
            UserRequest::Approval(Box::new(wire::permission(params)))
        };
        let asked = match request {
            UserRequest::Approval(_) => Asked::Permission,
            UserRequest::Question(_) => Asked::Question,
        };
        let number = id.get();
        if self.turn_refused() || self.stopping() {
            self.cancel(step, number, asked);
            return;
        }
        if !self.content(step) {
            self.refuse(step, id, method);
            return;
        }
        self.close_text(step);
        let call = match &request {
            UserRequest::Approval(permission) => short_id(&permission.call.id),
            UserRequest::Question(form) => short_id(&form.call),
        };
        // Only an approval says something of its call.
        if let UserRequest::Approval(permission) = &request
            && !call.is_empty()
        {
            self.call(step, permission.call.clone());
        }
        if self.state.requests.open.len() >= MAX_REQUESTS {
            self.cancel(step, number, asked);
            self.notice(step, NoticeCode::UnknownRequest, message(method));
            return;
        }
        let refusal = if self.part.refusal_ends(asked) {
            ChatChoice::RefuseAndStop
        } else {
            ChatChoice::Refuse
        };
        let (ask, offered, kind) = match request {
            UserRequest::Approval(permission) => self.permission_card(*permission),
            UserRequest::Question(form) => self.question_card(&form),
        };
        let complete = !matches!(
            kind,
            Kind::Permission { allow: None, .. } | Kind::Question { fields: None }
        );
        let answers = offered.into_iter().chain([refusal]).collect();
        self.state.requests.last += 1;
        let generation = self.state.open.generation;
        let request = format!("g{generation}-r{}", self.state.requests.last);
        let mut body = ChatItemBody::Request(ChatRequest {
            id: request.clone(),
            about: self.key_of(&call),
            ask,
            answers,
            complete,
            state: RequestState::Open,
        });
        body.bound();
        let kept = matches!(&body, ChatItemBody::Request(card) if card.complete);
        let kind = match kind {
            Kind::Permission { allow, refuse } => Kind::Permission {
                allow: allow.filter(|_| kept),
                refuse,
            },
            Kind::Question { fields } => Kind::Question {
                fields: fields.filter(|_| kept),
            },
        };
        let turn = self.state.turns.turn.clone();
        self.state.requests.open.push(Card {
            id: request.clone(),
            number: number.to_owned(),
            turn: turn.clone().unwrap_or_default(),
            call,
            ask: kind,
            answer: None,
        });
        step.events.push(Event::Item(ItemUpdate {
            key: request,
            turn,
            open: true,
            body,
        }));
    }

    /// A request with the number of an open card closes it, whatever it turns out to ask: a
    /// button of the card must not answer the new one.
    pub(super) fn number_used(&mut self, step: &mut Step, id: &RawValue) {
        if let Some(at) = self.card_of(id.get()) {
            self.close_card(step, at);
        }
    }

    /// The card of an approval: what it asks, what it offers beside refusing and what is kept.
    fn permission_card(
        &self,
        permission: PermissionRequest,
    ) -> (ChatAsk, Option<ChatChoice>, Kind) {
        let PermissionRequest {
            call,
            unreadable,
            texts,
            allow,
            reject,
        } = permission;
        let (ask, shown) = self.approval(&call, &texts);
        let allow = match allow.as_slice() {
            [Some(one)] if shown && !unreadable => Some(one.clone()),
            _ => None,
        };
        let offered = allow.is_some().then_some(ChatChoice::AllowOnce);
        let kind = Kind::Permission {
            allow,
            refuse: reject,
        };
        (ask, offered, kind)
    }

    fn question_card(&self, form: &FormRequest) -> (ChatAsk, Option<ChatChoice>, Kind) {
        let read = form::read(self.part, form);
        let (fields, slots) =
            read.map_or((Vec::new(), None), |(fields, slots)| (fields, Some(slots)));
        // Fields are answered with their values, a form without any with a button.
        let accept = slots.as_ref().is_some_and(Vec::is_empty);
        let ask = ChatAsk::Question {
            text: visible(&form.message),
            fields,
        };
        let offered = accept.then_some(ChatChoice::Accept);
        (ask, offered, Kind::Question { fields: slots })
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
        let Some((result, refusal)) = reply(&card.ask, answer) else {
            step.events.push(Event::AnswerFailed { request });
            return;
        };
        let line = wire::result(&card.number, &result);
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
        if !card.refused() || !self.part.refusal_ends(card.asked()) {
            return;
        }
        // The tool drops the others of the turn without a word.
        let cards = |requests: &Requests| {
            let mut others = requests.open.iter();
            others.position(|other| other.turn == card.turn)
        };
        while let Some(at) = cards(&self.state.requests) {
            self.drop_card(step, at);
        }
    }

    /// A stop closes every card and allows nothing.
    pub(super) fn cancel_requests(&mut self, step: &mut Step) {
        while !self.state.requests.open.is_empty() {
            self.drop_card(step, 0);
        }
    }

    /// Closes a card, with `cancelled` as its reply unless one was written.
    fn drop_card(&mut self, step: &mut Step, at: usize) {
        let card = &self.state.requests.open[at];
        if card.answer.is_none() {
            let (number, asked) = (card.number.clone(), card.asked());
            self.cancel(step, &number, asked);
        }
        self.close_card(step, at);
    }

    /// A card of this turn is open.
    pub(super) fn asks_in(&self, turn: &str) -> bool {
        let mut cards = self.state.requests.open.iter();
        cards.any(|card| card.turn == turn)
    }

    /// A card of the open turn waits for its answer to arrive.
    pub(super) fn asking(&self) -> bool {
        !self.state.requests.open.is_empty()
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
        self.drop_card(step, at);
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
            if card.asked() == Asked::Permission {
                self.state.requests.refused_calls.push(card.call.clone());
            }
            self.state.requests.refused |= self.part.refusal_ends(card.asked());
        }
        step.events.push(Event::RequestClosed {
            request: card.id.clone(),
        });
        card
    }

    fn cancel(&mut self, step: &mut Step, number: &str, asked: Asked) {
        let result = match asked {
            Asked::Permission => json!({"outcome": {"outcome": "cancelled"}}),
            Asked::Question => json!({"action": "cancel"}),
        };
        self.tell(step, wire::result(number, &result));
    }

    /// The open turn has a refusal that ends it.
    pub(super) fn turn_refused(&self) -> bool {
        let requests = &self.state.requests;
        let mut written = requests.open.iter().filter(|card| card.refused());
        self.state.turns.turn.is_some()
            && (requests.refused || written.any(|card| self.part.refusal_ends(card.asked())))
    }

    /// An approval of the call was refused. A declined question refuses no call.
    pub(super) fn call_refused(&self, call: &str) -> bool {
        let requests = &self.state.requests;
        let mut written = requests.open.iter().filter(|card| card.refused());
        !call.is_empty()
            && (requests.refused_calls.iter().any(|refused| refused == call)
                || written.any(|card| card.call == call && card.asked() == Asked::Permission))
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

/// The result that answers a card, and whether it refuses. `None`: the card does not offer it.
fn reply(card: &Kind, answer: &ChatAnswer) -> Option<(Value, bool)> {
    let outcome = |outcome: Value| json!({"outcome": outcome});
    let selected = |option: &String| outcome(json!({"outcome": "selected", "optionId": option}));
    let accept = |content: Map<String, Value>| json!({"action": "accept", "content": content});
    let refuses = matches!(
        answer,
        ChatAnswer::Choice {
            choice: ChatChoice::Refuse | ChatChoice::RefuseAndStop
        }
    );
    let result = match (card, answer) {
        (Kind::Permission { refuse, .. }, _) if refuses => refuse
            .as_ref()
            .map_or_else(|| outcome(json!({"outcome": "cancelled"})), selected),
        (Kind::Question { .. }, _) if refuses => json!({"action": "decline"}),
        (
            Kind::Permission { allow, .. },
            ChatAnswer::Choice {
                choice: ChatChoice::AllowOnce,
            },
        ) => selected(allow.as_ref()?),
        (
            Kind::Question {
                fields: Some(slots),
            },
            ChatAnswer::Choice {
                choice: ChatChoice::Accept,
            },
        ) if slots.is_empty() => accept(Map::new()),
        (
            Kind::Question {
                fields: Some(slots),
            },
            ChatAnswer::Fields { fields },
        ) if !slots.is_empty() => accept(form::content(slots, fields)?),
        _ => return None,
    };
    Some((result, refuses))
}
