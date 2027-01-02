//! Turns: instructions, their start and end, failures, warnings, usage and the skills.

mod quota;

use super::wire::{self, ErrorInfo};
use super::{MAX_MESSAGE, OpenItem, Pending, Phase, Session, message};
use crate::adapter::{
    ChatCommand, ChatContent, Event, FailReason, InstructImage, ItemUpdate, Step, TokenCount,
    TurnBy, TurnEnd,
};
use crate::model::text::{clean, cut_end, sha256_hex, short_id};
use crate::model::{ChatItemBody, ChosenSettings, ItemStatus, NoticeCode, NoticeLevel};
use serde_json::value::RawValue;
use serde_json::{Value, json};

/// The actor's limit of the command list, kept here too so the state stays bounded.
const MAX_SKILLS: usize = 500;
const MAX_WARNINGS: usize = 100;
/// It tells the user to trust the folder in their settings, but we opened it that way.
const UNTRUSTED_WARNING: &str = "Project-local config, hooks, and exec policies are disabled";

fn failure(info: Option<&RawValue>) -> FailReason {
    let (name, status) = match info.and_then(wire::read::<ErrorInfo>) {
        Some(ErrorInfo::Name(name)) => (name, None),
        Some(ErrorInfo::Detailed(map)) => match map.into_iter().next() {
            Some((name, detail)) => (name, detail.http_status_code),
            None => return FailReason::Other,
        },
        None => return FailReason::Other,
    };
    let connection = matches!(
        name.as_str(),
        "httpConnectionFailed" | "responseStreamConnectionFailed" | "responseStreamDisconnected"
    );
    match name.as_str() {
        "contextWindowExceeded" => FailReason::ContextFull,
        // Ends like the usage limits, but passes by itself.
        "rateLimitExceeded" | "serverOverloaded" | "internalServerError" => FailReason::Server,
        "sessionBudgetExceeded" => FailReason::UsageLimit,
        name if name.ends_with("LimitExceeded") => FailReason::UsageLimit,
        "unauthorized" => FailReason::SignIn,
        _ => match status {
            Some(401) => FailReason::SignIn,
            Some(429 | 500..=599) => FailReason::Server,
            None if connection => FailReason::Network,
            _ => FailReason::Other,
        },
    }
}

impl wire::Turn {
    /// How it ended; `None` while it runs.
    pub(super) fn end(&self) -> Option<TurnEnd> {
        Some(match (self.status.as_str(), self.error.as_ref()) {
            ("completed", None) => TurnEnd::Completed,
            ("failed", Some(error)) => TurnEnd::Failed {
                reason: failure(error.codex_error_info.as_deref()),
                message: message(&error.message),
            },
            ("interrupted", None) => TurnEnd::Interrupted,
            ("inProgress", _) => return None,
            // A future status or a contradictory payload cannot certify
            // completion, even when it came in a turn/completed envelope.
            _ => TurnEnd::Quiet,
        })
    }
}

impl Session {
    /// The content as Codex reads it. A command is a skill.
    fn input(&self, content: &ChatContent) -> Vec<Value> {
        let text = |text: &str| json!({"type": "text", "text": text, "text_elements": []});
        match content {
            ChatContent::Text { text: said, .. } => vec![text(said)],
            ChatContent::Command { name, args } => {
                let said = format!("${name} {args}");
                let mut input = vec![text(said.trim_end())];
                if let Some(path) = self.0.skills.get(name) {
                    input.push(json!({"type": "skill", "name": name, "path": path}));
                }
                input
            }
        }
    }

    /// Whether an instruction can be written now.
    fn takes(&mut self, step: &mut Step, instruction: &str) -> Option<String> {
        if self.0.phase != Phase::Opened {
            return None;
        }
        if self.0.closing {
            step.events.push(Event::Returned {
                instruction: instruction.to_owned(),
            });
            return None;
        }
        self.0.thread.clone()
    }

    pub(super) fn instruct(
        &mut self,
        step: &mut Step,
        id: String,
        content: &ChatContent,
        settings: &ChosenSettings,
        images: &[InstructImage],
    ) {
        let Some(thread) = self.takes(step, &id) else {
            return;
        };
        // "The tool's own" is a value too: it is worked out and sent when it is not in force.
        let model = self.model_for(settings.model.as_ref());
        let used = model.as_deref().or(self.0.model.as_deref());
        let effort = self.effort_for(settings.effort.as_ref(), used);
        // While another instruction is on its way, nothing that is held is trusted.
        let unsure = self.turn_unanswered();
        let model = model.filter(|model| unsure || self.0.model.as_ref() != Some(model));
        let effort = effort.filter(|effort| unsure || self.0.effort.as_ref() != Some(effort));
        let mut input = self.input(content);
        input.extend(
            images
                .iter()
                .map(|image| json!({"type": "localImage", "path": image.path.to_string_lossy()})),
        );
        let mut params = json!({
            "threadId": thread,
            "clientUserMessageId": id,
            "input": input,
        });
        if let Some(model) = &model {
            params["model"] = json!(model);
        }
        if let Some(effort) = &effort {
            params["effort"] = json!(effort);
        }
        let rights = match self.turn_rights(settings, &mut params) {
            Ok(rights) => rights,
            Err(why) => {
                self.refused(step, id, why);
                return;
            }
        };
        if rights.is_some() && settings.permission.is_some() {
            self.notice_profile(step);
        }
        self.0.awaiting.insert(id.clone());
        self.0.guessed = false;
        self.0.unechoed.insert(id.clone());
        let pending = Pending::Turn {
            instruction: id,
            model,
            effort,
            rights,
            disowned: false,
        };
        self.request(step, pending, "turn/start", params);
    }

    pub(super) fn steer(&mut self, step: &mut Step, id: String, turn: &str, content: &ChatContent) {
        let Some(thread) = self.takes(step, &id) else {
            return;
        };
        let params = json!({
            "threadId": thread,
            "expectedTurnId": self.full_turn(turn),
            "clientUserMessageId": id,
            "input": self.input(content),
        });
        self.0.unechoed.insert(id.clone());
        let pending = Pending::Steer { instruction: id };
        self.request(step, pending, "turn/steer", params);
    }

    pub(super) fn notification(&mut self, step: &mut Step, method: &str, params: &RawValue) {
        let scope = wire::read::<wire::Scope>(params).and_then(|scope| scope.thread_id);
        let warning = matches!(method, "warning" | "configWarning" | "deprecationNotice");
        // A resumed thread can warn before the reply that names it. Nothing else may come then.
        let ours = match &self.0.open.conversation {
            Some(asked) if warning && self.0.phase == Phase::Opening => Some(&asked.id),
            _ => self.0.thread.as_ref(),
        };
        // Also for a request of a subagent's thread, which was shown like any other.
        if method == "serverRequest/resolved" {
            self.resolved(step, params);
            return;
        }
        if scope.is_some() && scope.as_ref() != ours {
            return;
        }
        if scope.is_some() {
            self.live_line(step, method, params);
        }
        match method {
            _ if warning => self.warning(step, params),
            "skills/changed" if self.0.phase == Phase::Opened => self.ask_skills(step),
            _ if scope.is_none() => {}
            "turn/started" => self.turn_started(step, params),
            "turn/completed" => self.turn_completed(step, params),
            "thread/settings/updated" => self.settings_updated(step, params),
            "error" => self.retrying(step, params),
            "thread/tokenUsage/updated" => usage(step, params),
            "turn/plan/updated" => self.plan_updated(step, params),
            "item/started" => self.item(step, params, false),
            "item/completed" => self.item(step, params, true),
            "item/agentMessage/delta"
            | "item/plan/delta"
            | "item/commandExecution/outputDelta"
            | "item/reasoning/summaryTextDelta" => self.delta(step, params),
            "item/fileChange/patchUpdated" => self.patch_updated(step, params),
            _ => {}
        }
    }

    fn turn_started(&mut self, step: &mut Step, params: &RawValue) {
        if let Some(notice) = wire::read::<wire::TurnNotice>(params) {
            self.start_turn(step, &notice.turn.id);
        }
    }

    /// `id` as Codex wrote it. Once for each turn.
    pub(super) fn start_turn(&mut self, step: &mut Step, id: &str) {
        let turn = short_id(id);
        if self.0.turn.as_ref() == Some(&turn) || self.0.ended.as_ref() == Some(&turn) {
            return;
        }
        // Its end never came. One turn is open at a time.
        if let Some(lost) = self.0.turn.clone() {
            self.end_turn(step, lost, TurnEnd::Interrupted, false);
        }
        // A compaction asked for before the waiting instruction comes first.
        let quiet = self.0.compacts > 0 && (self.0.awaiting.is_empty() || !self.0.compact_behind);
        let by = if quiet || !self.0.awaiting.is_empty() {
            TurnBy::User
        } else {
            TurnBy::Tool
        };
        if quiet {
            self.0.compacts -= 1;
        } else {
            self.0.awaiting.clear();
            self.0.compact_behind = false;
        }
        let long = turn != id && id.len() <= MAX_MESSAGE;
        self.0.long_turn = long.then(|| id.to_owned());
        self.0.turn = Some(turn.clone());
        step.events.push(Event::TurnStarted { turn, by, quiet });
    }

    fn turn_completed(&mut self, step: &mut Step, params: &RawValue) {
        let Some(notice) = wire::read::<wire::TurnNotice>(params) else {
            return;
        };
        let turn = short_id(&notice.turn.id);
        // The late end of an earlier turn does not end this one.
        if self.0.turn.as_ref() != Some(&turn) {
            return;
        }
        // Generic rate errors, spend controls and session budgets share
        // user-facing error groups. Only this exact server code is evidence.
        if notice.turn.status == "failed"
            && notice
                .turn
                .error
                .as_ref()
                .and_then(|error| error.codex_error_info.as_deref())
                .and_then(wire::read::<String>)
                .as_deref()
                == Some("usageLimitExceeded")
        {
            step.quota = Some(crate::adapter::QuotaSignal::Reached { turn: turn.clone() });
        }
        let interrupted = notice.turn.status == "interrupted";
        let end = notice.turn.end().unwrap_or(TurnEnd::Quiet);
        self.end_turn(step, turn, end, interrupted);
    }

    /// Closes what the turn left open, then ends it. A command may still be running: the list
    /// of work says which, and after the user's interrupt those of this turn are ended.
    pub(super) fn end_turn(
        &mut self,
        step: &mut Step,
        turn: String,
        end: TurnEnd,
        interrupted: bool,
    ) {
        self.0.items.retain(|key, item: &mut OpenItem| {
            let left = item.turn == turn && !item.command;
            if left {
                step.events.push(Event::Closed {
                    key: key.clone(),
                    status: ItemStatus::Stopped,
                });
            }
            !left
        });
        self.0.turn = None;
        self.0.ended = Some(turn.clone());
        step.events.push(Event::TurnEnded {
            turn: turn.clone(),
            end,
        });
        if self.0.items.values().any(|item| item.command) {
            self.ask_work(step, interrupted.then_some(turn));
        }
    }

    /// One notice per turn, rewritten on every try.
    fn retrying(&mut self, step: &mut Step, params: &RawValue) {
        let Some(notice) = wire::read::<wire::ErrorNotice>(params) else {
            return;
        };
        let turn = short_id(&notice.turn_id);
        // A final error comes again with the end of the turn.
        if !notice.will_retry || self.0.turn.as_ref() != Some(&turn) {
            return;
        }
        let key = format!("{turn}/retry");
        let item = OpenItem {
            turn: turn.clone(),
            ..OpenItem::default()
        };
        self.0.items.insert(key.clone(), item);
        step.events.push(Event::Item(ItemUpdate {
            key,
            turn: Some(turn),
            open: true,
            body: ChatItemBody::Notice {
                level: NoticeLevel::Info,
                code: NoticeCode::Retrying,
                text: message(&notice.error.message),
            },
        }));
    }

    fn warning(&mut self, step: &mut Step, params: &RawValue) {
        let Some(warning) = wire::read::<wire::Warning>(params) else {
            return;
        };
        let Some(mut text) = warning.message.or(warning.summary) else {
            return;
        };
        if text.starts_with(UNTRUSTED_WARNING) {
            return;
        }
        if let Some(details) = warning.details {
            text.push('\n');
            text.push_str(&details);
        }
        let mut text = clean(&text);
        cut_end(&mut text, MAX_MESSAGE);
        let hash = sha256_hex(text.as_bytes());
        if self.0.warned.len() >= MAX_WARNINGS || !self.0.warned.insert(hash) {
            return;
        }
        let generation = self.0.open.generation;
        step.events.push(Event::Item(ItemUpdate {
            key: format!("g{generation}/warning/{}", self.0.warned.len()),
            turn: None,
            open: false,
            body: ChatItemBody::Notice {
                level: NoticeLevel::Info,
                code: NoticeCode::Tool,
                text,
            },
        }));
    }

    pub(super) fn skills(&mut self, step: &mut Step, result: &RawValue) {
        let Some(reply) = wire::read::<wire::Skills>(result) else {
            return;
        };
        self.0.skills.clear();
        let mut commands = Vec::new();
        for skill in reply.data.into_iter().flat_map(|folder| folder.skills) {
            if !skill.enabled
                || commands.len() == MAX_SKILLS
                || self.0.skills.contains_key(&skill.name)
                // A name that had to be changed would not reach the skill.
                || skill.name.len() > 256
                || clean(&skill.name) != skill.name
                // A cut path would not lead to the skill, and the state keeps every one.
                || skill.path.len() > MAX_MESSAGE
            {
                continue;
            }
            commands.push(ChatCommand {
                name: skill.name.clone(),
                description: message(&skill.description),
            });
            self.0.skills.insert(skill.name, skill.path);
        }
        step.events.push(Event::Commands(commands));
    }
}

fn usage(step: &mut Step, params: &RawValue) {
    let Some(usage) = wire::read::<wire::Usage>(params) else {
        return;
    };
    let wire::TokenUsage {
        total,
        last,
        model_context_window,
    } = usage.token_usage;
    step.events.push(Event::Context {
        used: Some(last.total_tokens),
        size: model_context_window,
    });
    // As for the CLI tasks, `input` includes what was read from the cache.
    step.events.push(Event::Tokens(TokenCount {
        input: total.input_tokens,
        output: total.output_tokens,
        cache_read: total.cached_input_tokens,
        cache_write: total.cache_write_input_tokens,
    }));
}
