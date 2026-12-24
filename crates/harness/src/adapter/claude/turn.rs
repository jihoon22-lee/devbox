//! Instructions and turns: what is sent, when it is in the conversation, how a turn starts and
//! ends, and what the tool says around it.

use super::wire::{self, TurnResult};
use super::{Pending, Session, message};
use crate::adapter::{
    ChatContent, Command, Event, FailReason, ItemUpdate, ProcessStep, Step, TokenCount, TurnBy,
    TurnEnd, WriteKind,
};
use crate::model::text::{clean, visible};
use crate::model::{ChatItemBody, ChatOutput, ItemStatus, NoticeCode, NoticeLevel};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;

const HOOK_BLOCKED: &str = "이 지시는 훅이 막았습니다.";
const LEFT: &str = "도구가 다른 대화로 넘어가서 멈췄습니다.";
/// How long a tool that was asked to end gets before its scope is stopped.
const LEAVING: Duration = Duration::from_secs(10);

/// An instruction of ours the tool is not done with. Never its words: of a command only the name.
/// Forgotten when it is over.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Given {
    id: String,
    kind: GivenKind,
    state: GivenState,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum GivenKind {
    #[default]
    Text,
    Command {
        #[serde(default)]
        name: String,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum GivenState {
    #[default]
    Written,
    Waiting,
    Accepted,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Turn {
    /// `g<generation>-t<from 1>`.
    id: String,
    /// The model has said something or called a tool in this turn.
    said: bool,
}

impl Turn {
    pub(super) fn id(&self) -> &str {
        &self.id
    }

    pub(super) fn said(&mut self, something: bool) {
        self.said |= something;
    }
}

/// The tool went to another conversation and was asked to end.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Left {
    Ending,
    /// Its scope was asked to be stopped too, or it has ended.
    Stopped,
}

fn reason(result: &TurnResult, error: Option<&str>) -> FailReason {
    let status = result.api_error_status;
    let terminal = result.terminal_reason.as_deref();
    let api = result.api_error.as_deref();
    let is = |names: &[&str]| error.is_some_and(|error| names.contains(&error));
    if matches!(
        terminal,
        Some("prompt_too_long" | "blocking_limit" | "rapid_refill_breaker")
    ) {
        FailReason::ContextFull
    } else if matches!(status, Some(401 | 403))
        || is(&[
            "authentication_failed",
            "oauth_org_not_allowed",
            "account_on_hold",
        ])
        || api == Some("no_credential")
    {
        FailReason::SignIn
    } else if status == Some(429) || is(&["rate_limit", "billing_error"]) {
        FailReason::UsageLimit
    // A dropped connection is also called a server error.
    } else if api == Some("connection_failed") {
        FailReason::Network
    } else if status.is_some_and(|status| status >= 500) || is(&["server_error"]) {
        FailReason::Server
    } else {
        FailReason::Other
    }
}

impl Session {
    pub(super) fn instruct(
        &mut self,
        step: &mut Step,
        id: String,
        content: ChatContent,
        priority: &str,
    ) {
        if self.0.closing {
            step.events.push(Event::Returned { instruction: id });
            return;
        }
        let (kind, said) = match content {
            ChatContent::Text { text } => (GivenKind::Text, text),
            ChatContent::Command { name, args } => {
                let said = if args.is_empty() {
                    format!("/{name}")
                } else {
                    format!("/{name} {args}")
                };
                (GivenKind::Command { name }, said)
            }
        };
        let line = wire::user_message(&id, &said, priority);
        let write = WriteKind::Instruction(id.clone());
        self.0.given.push(Given {
            id,
            kind,
            state: GivenState::Written,
        });
        self.0.writes.push(step, write, line);
    }

    /// What a command of the daemon gets once the tool has left our conversation.
    pub(super) fn turned_away(&self, step: &mut Step, command: Command) {
        let event = match command {
            Command::Instruct { id, .. } | Command::Steer { id, .. } => {
                Event::Returned { instruction: id }
            }
            Command::Set { key, .. } => Event::SettingRefused {
                key,
                message: String::new(),
            },
            Command::Compact => Event::CompactFailed {
                message: String::new(),
            },
            Command::Interrupt { turn } => Event::InterruptFailed { turn },
            Command::Answer { .. } | Command::EndWork { .. } => return,
        };
        step.events.push(event);
    }

    pub(super) fn forget(&mut self, id: &str) {
        self.0.given.retain(|given| given.id != id);
    }

    fn state_of(&self, id: &str) -> Option<GivenState> {
        let given = self.0.given.iter().find(|given| given.id == id);
        given.map(|given| given.state)
    }

    /// One of ours is in the conversation now, whichever line said so. Nothing for an id that is
    /// not ours or was accepted before.
    pub(super) fn entered(&mut self, step: &mut Step, id: &str) {
        let Some(given) = (self.0.given.iter_mut())
            .find(|given| given.id == id && given.state != GivenState::Accepted)
        else {
            return;
        };
        given.state = GivenState::Accepted;
        let command = matches!(given.kind, GivenKind::Command { .. });
        step.events.push(Event::Accepted {
            instruction: id.to_owned(),
        });
        if self.0.turn.is_some() {
            return;
        }
        // Whether a command calls the model is not known yet.
        if command {
            self.0.held.push(id.to_owned());
        } else {
            self.begin(step, TurnBy::User);
        }
    }

    /// The model works in the main conversation. With no turn open one starts: `User` for the
    /// command that waited for this, else `Tool`.
    pub(super) fn working(&mut self, step: &mut Step, ids: &[String]) {
        for id in ids {
            self.entered(step, id);
        }
        if self.0.turn.is_none() {
            let by = if self.0.held.is_empty() {
                TurnBy::Tool
            } else {
                TurnBy::User
            };
            self.begin(step, by);
        }
    }

    fn begin(&mut self, step: &mut Step, by: TurnBy) {
        self.0.last_turn += 1;
        let id = format!("g{}-t{}", self.0.open.generation, self.0.last_turn);
        self.0.held.clear();
        self.0.blocked = None;
        self.0.api_error = None;
        self.0.message = Default::default();
        self.0.turn = Some(Turn {
            id: id.clone(),
            said: false,
        });
        step.events.push(Event::TurnStarted {
            turn: id,
            by,
            quiet: false,
        });
    }

    /// Closes what is still open in the turn, then `TurnEnded`.
    fn end_turn(&mut self, step: &mut Step, end: TurnEnd) {
        // A block that did not end the turn is still told in it.
        if self.0.turn.is_some()
            && let Some(reason) = self.0.blocked.take()
        {
            self.notice(step, NoticeLevel::Warning, NoticeCode::Tool, &reason);
        }
        let Some(turn) = self.0.turn.take() else {
            return;
        };
        self.0.api_error = None;
        let of_turn = format!("{}/", turn.id);
        self.0.used.retain(|(key, _)| !key.starts_with(&of_turn));
        self.0.plan_item = None;
        self.0.plan_approved = false;
        self.close_requests(step, Some(&turn.id));
        self.close_items(step, |item| item.turn.as_ref() == Some(&turn.id));
        step.events.push(Event::TurnEnded { turn: turn.id, end });
    }

    /// The line is of another conversation: closes everything, gives back what waited, asks for
    /// `Terminate`.
    pub(super) fn leave_conversation(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        // What the line says went in is not given back: whether it did is unknown.
        let mut named = line.uuids().to_vec();
        if line.kind.as_deref() == Some("command_lifecycle")
            && let Some(said) = line.read::<wire::Lifecycle>()
            && !matches!(said.state.as_deref(), Some("queued" | "cancelled"))
        {
            named.extend(said.command_uuid);
        }
        if self.0.turn.is_none() {
            let by = if self.0.held.is_empty() {
                TurnBy::Tool
            } else {
                TurnBy::User
            };
            self.begin(step, by);
        }
        // Also what belongs to no turn.
        self.close_requests(step, None);
        self.close_items(step, |_| true);
        let reason = FailReason::Other;
        let message = LEFT.into();
        self.end_turn(step, TurnEnd::Failed { reason, message });
        // What was only written may have been read: it stays unconfirmed.
        for given in std::mem::take(&mut self.0.given) {
            if given.state == GivenState::Waiting && !named.contains(&given.id) {
                step.events.push(Event::Returned {
                    instruction: given.id,
                });
            }
        }
        self.0.pending.clear();
        self.0.left = Some(Left::Ending);
        step.process = Some(ProcessStep::Terminate);
    }

    pub(super) fn leaving(&self) -> Option<Duration> {
        (self.0.left == Some(Left::Ending)).then_some(LEAVING)
    }

    pub(super) fn waited(&mut self, step: &mut Step) {
        if self.0.left == Some(Left::Ending) {
            self.0.left = Some(Left::Stopped);
            step.process = Some(ProcessStep::StopScope);
        }
    }

    pub(super) fn lifecycle(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        let Some(said) = line.read::<wire::Lifecycle>() else {
            return;
        };
        let Some(id) = said.command_uuid else {
            return;
        };
        let Some(state) = self.state_of(&id) else {
            return;
        };
        let accepted = state == GivenState::Accepted;
        // A command without a turn yet still needs its name for the result.
        let held = self.0.held.contains(&id);
        match said.state.as_deref() {
            Some("queued") if state == GivenState::Written => {
                for given in &mut self.0.given {
                    if given.id == id {
                        given.state = GivenState::Waiting;
                    }
                }
                step.events.push(Event::Waiting { instruction: id });
            }
            Some("started") => self.entered(step, &id),
            Some("cancelled") if !accepted => {
                self.forget(&id);
                step.events.push(Event::Returned { instruction: id });
            }
            // Only when lines are missing: it went in and is done.
            Some("completed") if !accepted => {
                let open = self.0.turn.is_some();
                self.entered(step, &id);
                if self.0.held.contains(&id) {
                    self.0.held.retain(|held| *held != id);
                    step.events.push(Event::Finished {
                        instruction: id.clone(),
                    });
                } else if !open {
                    self.end_turn(step, TurnEnd::Quiet);
                }
                self.forget(&id);
            }
            Some("completed" | "cancelled") if !held => self.forget(&id),
            _ => {}
        }
    }

    pub(super) fn result(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        let Some(result) = line.read::<TurnResult>() else {
            return;
        };
        if self.0.turn.is_none() && self.0.held.is_empty() {
            self.0.blocked = None;
            self.0.api_error = None;
            return;
        }
        let ending = result.prompt_ending.as_ref();
        let ending = ending.and_then(|ending| ending.kind.as_deref());
        // A block the hook told of may be of something steered in, not of this turn.
        let blocked = ending == Some("blocked_by_hook");
        if self.0.turn.is_some() {
            let end = self.end_of(&result, blocked);
            self.end_turn(step, end);
        } else {
            self.without_a_turn(step, &result, blocked);
        }
        self.count(step, &result);
        self.0.blocked = None;
        self.0.api_error = None;
        (self.0.given).retain(|given| given.state != GivenState::Accepted);
        self.ask_context(step);
    }

    fn end_of(&mut self, result: &TurnResult, blocked: bool) -> TurnEnd {
        let terminal = result.terminal_reason.as_deref();
        if terminal.is_some_and(|terminal| terminal.starts_with("aborted")) {
            return TurnEnd::Interrupted;
        }
        // The text of a blocked instruction's result holds the instruction.
        if blocked {
            let reason = FailReason::Other;
            let message = (self.0.blocked.take()).unwrap_or_else(|| HOOK_BLOCKED.into());
            return TurnEnd::Failed { reason, message };
        }
        if result.is_error != Some(true) {
            return TurnEnd::Completed;
        }
        // `result` may be the model's answer, not why it failed.
        let first = result.errors.as_ref().and_then(|errors| errors.first());
        let text = first.or(result.result.as_ref());
        TurnEnd::Failed {
            reason: reason(result, self.0.api_error.as_deref()),
            message: message(text.map_or("", String::as_str)),
        }
    }

    /// A command that did not call the model: what it wrote, or why it was blocked.
    fn without_a_turn(&mut self, step: &mut Step, result: &TurnResult, blocked: bool) {
        if !blocked && let Some(reason) = self.0.blocked.take() {
            self.notice(step, NoticeLevel::Warning, NoticeCode::Tool, &reason);
        }
        for id in std::mem::take(&mut self.0.held) {
            let given = self.0.given.iter().find(|given| given.id == id);
            let name = match given.map(|given| &given.kind) {
                Some(GivenKind::Command { name }) => visible(&format!("/{name}")),
                _ => continue,
            };
            if blocked {
                let reason = (self.0.blocked.take()).unwrap_or_else(|| HOOK_BLOCKED.into());
                self.notice(step, NoticeLevel::Warning, NoticeCode::Tool, &reason);
            } else {
                let output = clean(result.result.as_deref().unwrap_or_default());
                if !output.is_empty() {
                    let status = if result.is_error == Some(true) {
                        ItemStatus::Failed
                    } else {
                        ItemStatus::Done
                    };
                    step.events.push(Event::Item(ItemUpdate {
                        key: format!("{id}/output"),
                        turn: None,
                        open: false,
                        body: ChatItemBody::Tool {
                            name,
                            server: None,
                            input: String::new(),
                            output: ChatOutput {
                                text: output,
                                left_out: 0,
                            },
                            status,
                        },
                    }));
                }
            }
            step.events.push(Event::Finished { instruction: id });
        }
    }

    /// Adds what was used since the last result to the total of the conversation. `modelUsage`
    /// counts this process only, and `usage` leaves out subagents and compaction.
    fn count(&mut self, step: &mut Step, result: &TurnResult) {
        let used = result.model_usage_since_last_result.as_ref();
        let Some(used) = used.filter(|used| !used.is_empty()) else {
            return;
        };
        let mut total: TokenCount = self.0.tokens.or(self.0.open.tokens).unwrap_or_default();
        for model in used.values() {
            let number = |n: Option<u64>| n.unwrap_or_default();
            let read = number(model.cache_read_input_tokens);
            let written = number(model.cache_creation_input_tokens);
            let input = number(model.input_tokens).saturating_add(read);
            total.input = total.input.saturating_add(input.saturating_add(written));
            total.output = total.output.saturating_add(number(model.output_tokens));
            total.cache_read = total.cache_read.saturating_add(read);
            total.cache_write = total.cache_write.saturating_add(written);
        }
        self.0.tokens = Some(total);
        step.events.push(Event::Tokens(total));
    }

    /// How full the context is; the question calls no model.
    fn ask_context(&mut self, step: &mut Step) {
        let waiting = (self.0.pending.values()).any(|p| matches!(p, Pending::Context(_)));
        if waiting || self.0.closing {
            return;
        }
        let request = json!({"subtype": "get_context_usage", "detail": "summary"});
        self.ask(step, Pending::Context(0), WriteKind::Other, request);
        if let Some(write) = step.writes.last() {
            let number = self.0.last_request;
            self.0.pending.insert(number, Pending::Context(write.id));
        }
    }

    pub(super) fn context(&mut self, step: &mut Step, reply: Result<Option<&str>, String>) {
        let Ok(Some(body)) = reply else {
            return;
        };
        let usage: wire::ContextUsage = serde_json::from_str(body).unwrap_or_default();
        step.events.push(Event::Context {
            used: usage.total_tokens,
            size: usage.max_tokens,
        });
    }

    /// The notices of the open turn, and the reason a hook blocked an instruction. That line's
    /// `content` holds the user's words and is never read.
    pub(super) fn told(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        let Some(said) = line.read::<wire::Told>() else {
            return;
        };
        if let Some(outcome) = &said.prompt_submit_outcome
            && outcome.kind.as_deref() == Some("blocked_by_hook")
        {
            let mut reason = message(outcome.reason.as_deref().unwrap_or_default());
            if reason.is_empty() {
                reason = HOOK_BLOCKED.into();
            }
            // A turn that has spoken goes on: only what was steered into it is blocked.
            if self.0.turn.as_ref().is_some_and(|turn| turn.said) {
                self.notice(step, NoticeLevel::Warning, NoticeCode::Tool, &reason);
            } else {
                self.0.blocked = Some(reason);
            }
            return;
        }
        match line.subtype.as_deref() {
            Some("api_retry") => self.retrying(step, said),
            Some("model_fallback") => {
                let text = said.content.unwrap_or_default();
                self.notice(step, NoticeLevel::Info, NoticeCode::Tool, &text);
            }
            Some("informational") => {
                let level = match said.level.as_deref() {
                    Some("warning") => NoticeLevel::Warning,
                    Some("error") => NoticeLevel::Error,
                    _ => NoticeLevel::Info,
                };
                let text = said.content.unwrap_or_default();
                self.notice(step, level, NoticeCode::Tool, &text);
            }
            Some("notification") => {
                let text = said.text.unwrap_or_default();
                self.notice(step, NoticeLevel::Info, NoticeCode::Tool, &text);
            }
            _ => {}
        }
    }

    /// One notice per turn, rewritten on every try.
    fn retrying(&mut self, step: &mut Step, said: wire::Told) {
        let status = said.error_status.map(|status| format!("{status} "));
        let text = format!(
            "{}{} ({}/{})",
            status.unwrap_or_default(),
            said.error.as_deref().unwrap_or("unknown"),
            said.attempt.unwrap_or_default(),
            said.max_retries.unwrap_or_default(),
        );
        let body = ChatItemBody::Notice {
            level: NoticeLevel::Warning,
            code: NoticeCode::Retrying,
            text: message(&text),
        };
        step.events.push(self.in_turn("retry", body));
    }

    /// A closed item under the open turn, or under the generation between turns.
    pub(super) fn in_turn(&self, name: &str, body: ChatItemBody) -> Event {
        let turn = self.0.turn.as_ref().map(|turn| turn.id.clone());
        let before = turn.clone();
        let before = before.unwrap_or_else(|| format!("g{}", self.0.open.generation));
        Event::Item(ItemUpdate {
            key: format!("{before}/{name}"),
            turn,
            open: false,
            body,
        })
    }
}
