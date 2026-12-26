//! What the tool asks the user: the cards that are open, and how each one ends.

mod card;

use super::{Pending, Session, guard, items, questions, wire};
use crate::adapter::{Event, ItemUpdate, Step, WriteKind};
use crate::model::text::short_id;
use crate::model::{
    ChatAnswer, ChatChoice, ChatItemBody, ChatRequest, NoticeCode, NoticeLevel, RequestState,
};
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};
use serde_json::{Value, json};

const REFUSED: &str = "The user refused this.";
const UNSUPPORTED: &str = "Not supported by Devbox.";
const SAME_NUMBER: &str = "Claude Code가 이미 열린 요청의 번호로 다른 것을 물어 거절했습니다.";

/// Something the tool asks and has no answer to yet. Never a value of an answer.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Asked {
    key: String,
    /// The `request_id` as it came.
    wire: String,
    turn: Option<String>,
    what: What,
    answered: bool,
    /// The key of the call whose input the card showed.
    call: Option<String>,
    /// The card, while its call may still leave the turn: to tell it again without one.
    card: Option<ChatRequest>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum What {
    Permission {
        /// What "always" would add.
        #[serde(default)]
        rule: Option<Rule>,
        /// All of it is on the card, so it may be allowed.
        #[serde(default)]
        allow: bool,
    },
    Plan {
        #[serde(default)]
        allow: bool,
    },
    Questions {
        /// As they came, until the answer.
        #[serde(default)]
        questions: String,
        #[serde(default)]
        allow: bool,
    },
}

impl What {
    /// Only what is all on its card may be allowed.
    fn settle(&mut self, all: bool) {
        match self {
            Self::Permission { rule, allow } => {
                *allow = all;
                *rule = rule.take().filter(|_| all);
            }
            Self::Plan { allow } | Self::Questions { allow, .. } => *allow = all,
        }
    }
}

impl Default for What {
    fn default() -> Self {
        Self::Permission {
            rule: None,
            allow: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rule {
    tool: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content: Option<String>,
}

fn raw(response: Value) -> Option<Box<RawValue>> {
    to_raw_value(&response).ok()
}

fn response(wire: &str, response: impl Serialize) -> String {
    json!({"type": "control_response",
        "response": {"subtype": "success", "request_id": wire, "response": response}})
    .to_string()
}

fn deny() -> Value {
    json!({"behavior": "deny", "message": REFUSED})
}

/// Ends what asked, not the turn.
fn deny_and_stop() -> Value {
    json!({"behavior": "deny", "message": REFUSED, "interrupt": true})
}

impl Session {
    /// A line of ours that is written once more if it does not arrive.
    fn write_protocol(&mut self, step: &mut Step, line: String) {
        let again = line.clone();
        self.0
            .writes
            .push(step, WriteKind::Protocol { again }, line);
    }

    /// Answered in every phase: a tool that hears nothing waits.
    pub(super) fn control_request(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        let Some(said) = line.read::<wire::ControlRequest>() else {
            return;
        };
        let Some(id) = said.request_id else {
            return;
        };
        let request: wire::CanUseTool = said
            .request
            .and_then(|raw| serde_json::from_str(raw.get()).ok())
            .unwrap_or_default();
        let request = wire::ToolRequest {
            request_id: &id,
            request: &request,
        };
        self.route(step, &request);
    }

    fn route(&mut self, step: &mut Step, asked: &wire::ToolRequest<'_>) {
        let (id, request) = (asked.request_id, asked.request);
        let subtype = request.subtype.as_deref();
        // Before `Opened` and after `Close` too.
        if subtype == Some("hook_callback")
            && request.callback_id.as_deref() == Some(guard::CALLBACK)
        {
            let input = request.input.as_deref();
            let input: wire::HookInput = input
                .and_then(|raw| serde_json::from_str(raw.get()).ok())
                .unwrap_or_default();
            let asked = wire::HookCallback {
                request_id: id,
                source: input.source.as_deref(),
            };
            return self.keep_out(step, &asked);
        }
        if subtype == Some("can_use_tool") && self.is_open() {
            // One number for two questions: the tool can only be told no.
            if self.0.asked.iter().any(|asked| asked.wire == id) {
                self.write_protocol(step, response(id, deny()));
                self.notice(step, NoticeLevel::Warning, NoticeCode::Tool, SAME_NUMBER);
                return;
            }
            return self.asked(step, asked);
        }
        let error = json!({"type": "control_response",
            "response": {"subtype": "error", "request_id": id, "error": UNSUPPORTED}});
        self.write_protocol(step, error.to_string());
        if self.is_open() {
            let subtype = subtype.unwrap_or_default();
            self.notice(step, NoticeLevel::Info, NoticeCode::UnknownRequest, subtype);
        }
    }

    /// After a gap the list of the tool is right: closes what it no longer waits for and takes
    /// what we never saw as if its line came now.
    pub(super) fn reconcile(&mut self, step: &mut Step, waiting: &[wire::ToolRequest<'_>]) {
        let listed = |wire: &str| waiting.iter().any(|w| w.request_id == wire);
        let gone = self.0.asked.iter().filter(|asked| !listed(&asked.wire));
        let gone: Vec<String> = gone.map(|asked| asked.key.clone()).collect();
        for key in gone {
            self.close_request(step, &key);
        }
        for request in waiting {
            if !(self.0.asked.iter()).any(|asked| asked.wire == request.request_id) {
                self.route(step, request);
            }
        }
    }

    /// Only an exact delegation call can skip the card.
    fn asked(&mut self, step: &mut Step, request: &wire::ToolRequest<'_>) {
        let ask = request.request;
        let input: Option<Value> =
            (ask.input.as_deref()).and_then(|raw| serde_json::from_str(raw.get()).ok());
        if let Some((server, name)) = ask.tool_name.as_deref().and_then(items::mcp)
            && crate::delegate::own_tool(Some(server), name, &self.0.open).is_some()
        {
            let reply = match input {
                Some(input) if input.is_object() && !self.stopping() && !self.0.closing => {
                    json!({"behavior": "allow", "updatedInput": input})
                }
                _ => deny(),
            };
            self.write_protocol(step, response(request.request_id, reply));
            return;
        }
        let call = ask.tool_use_id.as_deref().and_then(|id| {
            let tool = ask.tool_name.as_deref().unwrap_or_default();
            let ran = input.as_ref().filter(|input| input.is_object());
            let at = self.call_of(&short_id(id), ask.agent_id.as_deref())?;
            self.asked_about(step, at, tool, ran)
        });
        let shown = input.as_ref().is_some_and(Value::is_object);
        let shown = (call.as_ref().filter(|_| shown)).map(|(key, _)| key.clone());
        let (about, turn) = match call {
            Some((key, turn)) => (Some(key), turn),
            // A subagent's request is not part of our turn.
            None if ask.agent_id.is_some() => (None, None),
            None => (None, self.turn_id()),
        };
        let tool = ask.tool_name.as_deref();
        let (mut card, mut what) = if tool == Some("AskUserQuestion") {
            let (card, questions) = questions::card(ask.input.as_deref());
            let what = What::Questions {
                questions,
                allow: false,
            };
            (card, what)
        } else {
            let plan = tool == Some("ExitPlanMode");
            let after = plan.then(|| self.after_plan());
            let (card, rule) = card::of(ask, input.as_ref(), turn.is_none(), after);
            let what = if plan {
                What::Plan { allow: false }
            } else {
                What::Permission { rule, allow: false }
            };
            (card, what)
        };
        let about = about.or_else(|| {
            let id = ask.tool_use_id.as_deref()?;
            self.plan_of(&short_id(id))
                .filter(|_| tool == Some("ExitPlanMode"))
        });
        let key = format!(
            "g{}-{}",
            self.0.open.generation,
            short_id(request.request_id)
        );
        card.id = key.clone();
        card.about = about;
        card.state = RequestState::Open;
        what.settle(fits(&card));
        // Only a subagent's call runs on while it is asked about.
        let leaves = turn.is_some() && ask.agent_id.is_some();
        let kept = leaves.then(|| bounded(card.clone()));
        self.0.asked.push(Asked {
            key: key.clone(),
            wire: request.request_id.to_owned(),
            turn: turn.clone(),
            what,
            answered: false,
            call: shown,
            card: kept,
        });
        step.events.push(Event::Item(ItemUpdate {
            key,
            turn,
            open: true,
            body: ChatItemBody::Request(card),
        }));
    }

    /// What waits for an answer about these calls goes on without a turn.
    pub(super) fn tell_requests_again(&mut self, step: &mut Step, calls: &[String]) {
        for asked in &mut self.0.asked {
            let about =
                |card: &mut ChatRequest| card.about.as_ref().is_some_and(|key| calls.contains(key));
            if asked.turn.is_none() {
                continue;
            }
            let Some(mut card) = asked.card.take_if(about) else {
                continue;
            };
            card::stops_only_that(&mut card);
            let card = bounded(card);
            asked.what.settle(card.complete);
            asked.turn = None;
            step.events.push(Event::Item(ItemUpdate {
                key: asked.key.clone(),
                turn: None,
                open: true,
                body: ChatItemBody::Request(card),
            }));
        }
    }

    /// Once: `RequestClosed`, then nothing more is known about it.
    fn close_request(&mut self, step: &mut Step, key: &str) {
        let Some(at) = self.0.asked.iter().position(|asked| asked.key == key) else {
            return;
        };
        let closed = self.0.asked.remove(at);
        self.closed_request(&closed.wire);
        let request = closed.key;
        step.events.push(Event::RequestClosed { request });
    }

    /// Closes the requests of a turn that ends, or with `None` every one.
    pub(super) fn close_requests(&mut self, step: &mut Step, turn: Option<&str>) {
        let mut closed = Vec::new();
        self.0.asked.retain(|asked| {
            let close = turn.is_none() || asked.turn.as_deref() == turn;
            if close {
                closed.push(asked.wire.clone());
                let request = asked.key.clone();
                step.events.push(Event::RequestClosed { request });
            }
            !close
        });
        for wire in closed {
            self.closed_request(&wire);
        }
    }

    /// `control_cancel_request`: the tool no longer waits.
    pub(super) fn withdrawn(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        let said: Option<wire::ControlRequest> = line.read();
        let Some(id) = said.and_then(|said| said.request_id) else {
            return;
        };
        // A stop that fails afterwards has nothing left to refuse.
        for pending in self.0.pending.values_mut() {
            if let Pending::Interrupt { wire, .. } = pending
                && wire.as_ref() == Some(&id)
            {
                *wire = None;
            }
        }
        // Still open, so no answer of ours was written: what was allowed was not this card's.
        let asked = self.0.asked.iter().find(|asked| asked.wire == id);
        if let Some((key, call)) = asked.map(|a| (a.key.clone(), a.call.clone())) {
            if let Some(call) = call {
                self.not_shown(&call);
            }
            self.close_request(step, &key);
        }
    }

    /// An answer to what is no longer asked, or was answered, is dropped.
    pub(super) fn answer(&mut self, step: &mut Step, key: &str, answer: &ChatAnswer) {
        // After a stop nothing may be allowed: the tool may read an allow before it withdraws
        // the card.
        let stopping = self.stopping() || self.0.closing;
        let Some(asked) = (self.0.asked.iter_mut()).find(|a| a.key == key && !a.answered) else {
            return;
        };
        let choice = match answer {
            ChatAnswer::Choice { choice } => Some(*choice),
            ChatAnswer::Fields { .. } => None,
        };
        let refuses = matches!(choice, Some(ChatChoice::Refuse | ChatChoice::RefuseAndStop));
        if stopping && !refuses {
            let request = key.to_owned();
            step.events.push(Event::AnswerFailed { request });
            return;
        }
        let said = match (&asked.what, choice) {
            (What::Permission { allow: true, .. }, Some(ChatChoice::AllowOnce)) => {
                raw(json!({"behavior": "allow"}))
            }
            (What::Plan { allow: true }, Some(ChatChoice::AllowOnce)) => {
                self.0.plan_approved = true;
                raw(json!({"behavior": "allow"}))
            }
            (
                What::Permission {
                    rule: Some(rule), ..
                },
                Some(ChatChoice::AllowChat),
            ) => {
                let mut added = json!({"toolName": rule.tool});
                if let Some(content) = &rule.content {
                    added["ruleContent"] = json!(content);
                }
                raw(
                    json!({"behavior": "allow", "updatedPermissions": [{"type": "addRules",
                    "rules": [added], "behavior": "allow", "destination": "session"}]}),
                )
            }
            (
                What::Questions {
                    questions,
                    allow: true,
                },
                None,
            ) => match answer {
                ChatAnswer::Fields { fields } => questions::answered(questions, fields),
                ChatAnswer::Choice { .. } => None,
            },
            (_, Some(ChatChoice::Refuse)) => raw(deny()),
            (_, Some(ChatChoice::RefuseAndStop)) => {
                asked.answered = true;
                let kind = WriteKind::Answer(key.to_owned());
                let wire = asked.wire.clone();
                let Some(turn) = asked.turn.clone() else {
                    let line = response(&wire, deny_and_stop());
                    return self.0.writes.push(step, kind, line);
                };
                self.interrupt(step, &turn, kind);
                if let Some(Pending::Interrupt {
                    wire: stops, card, ..
                }) = self.0.pending.get_mut(&self.0.last_request)
                {
                    *stops = Some(wire);
                    *card = Some(key.to_owned());
                }
                return;
            }
            _ => None,
        };
        let Some(said) = said else {
            let request = key.to_owned();
            step.events.push(Event::AnswerFailed { request });
            return;
        };
        asked.answered = true;
        let line = response(&asked.wire, said);
        let kind = WriteKind::Answer(key.to_owned());
        self.0.writes.push(step, kind, line);
    }

    /// `interrupt {cancel_queued: true}`. A failed stop remembers which card sent it.
    pub(super) fn interrupt(&mut self, step: &mut Step, turn: &str, kind: WriteKind) {
        if let Some(open) = self.0.turn.as_mut().filter(|open| open.id == turn) {
            open.stopping = true;
        }
        let pending = Pending::Interrupt {
            turn: turn.to_owned(),
            wire: None,
            card: None,
        };
        let request = json!({"subtype": "interrupt", "cancel_queued": true});
        self.ask(step, pending, kind, request);
    }

    pub(super) fn interrupted(
        &mut self,
        step: &mut Step,
        turn: String,
        wire: Option<String>,
        card: Option<String>,
        reply: Result<Option<&str>, String>,
    ) {
        if reply.is_ok() {
            return self.stop_taken(Some(&turn));
        }
        self.stop_failed(&turn);
        step.events.push(match card {
            Some(request) => Event::CardStopFailed { turn, request },
            None => Event::InterruptFailed { turn },
        });
        // The card is closed and the tool still waits for it.
        if let Some(wire) = wire {
            self.write_protocol(step, response(&wire, deny_and_stop()));
        }
    }

    /// A line reached the tool. Of an answer that is all the sign there is.
    pub(super) fn wrote(&mut self, step: &mut Step, id: u64) {
        if let Some(WriteKind::Answer(key)) = self.0.writes.wrote(id) {
            self.close_request(step, &key);
        }
    }

    /// A stop that did not arrive gets no answer: it is forgotten and stops nothing.
    pub(super) fn stop_lost(&mut self, events: &[Event]) {
        for event in events {
            let Event::InterruptFailed { turn: lost } = event else {
                continue;
            };
            let ours = self.0.pending.iter().rev().find(|(_, pending)| {
                matches!(pending, Pending::Interrupt { turn, card: None, .. } if turn == lost)
            });
            if let Some(number) = ours.map(|(number, _)| *number) {
                self.0.pending.remove(&number);
            }
            self.stop_failed(lost);
        }
    }

    /// An answer that did not arrive can be given again, unless its request is closed by now. A
    /// stop that did not arrive is told even then: the turn goes on.
    pub(super) fn answer_lost(&mut self, step: &mut Step) {
        let mut closed = false;
        step.events.retain_mut(|event| {
            let Event::AnswerFailed { request } = event else {
                return true;
            };
            let asked = self.0.asked.iter().find(|a| a.key == *request);
            // A plan whose yes did not arrive was not approved. A closed request may have been one.
            if asked
                .as_ref()
                .is_none_or(|a| matches!(a.what, What::Plan { .. }))
            {
                self.0.plan_approved = false;
            }
            let mut stopped = None;
            self.0.pending.retain(|_, pending| match pending {
                Pending::Interrupt { turn, card, .. } if card.as_ref() == Some(request) => {
                    stopped = Some(turn.clone());
                    false
                }
                _ => true,
            });
            if let Some(turn) = &stopped {
                self.stop_failed(turn);
            }
            if let Some(asked) = self.0.asked.iter_mut().find(|a| a.key == *request) {
                asked.answered = false;
                return true;
            }
            closed = true;
            let Some(turn) = stopped else {
                return false;
            };
            *event = Event::CardStopFailed {
                turn,
                request: request.clone(),
            };
            true
        });
        // The turn has closed the card, and a subagent may still wait: the tool's list opens it.
        if closed && self.runs_on() {
            self.ask_about_requests(step);
        }
    }
}

/// The card within the limits of an item.
fn bounded(card: ChatRequest) -> ChatRequest {
    let mut body = ChatItemBody::Request(card);
    body.bound();
    match body {
        ChatItemBody::Request(card) => card,
        _ => ChatRequest::default(),
    }
}

/// Whether the card is still all of it once it is within the limits of an item.
fn fits(card: &ChatRequest) -> bool {
    bounded(card.clone()).complete
}
