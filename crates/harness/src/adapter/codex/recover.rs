//! Reopening a conversation, and reading back what lines that are missing said.

use super::wire::{self, History, LastTurn, ThreadStatus};
use super::{Pending, Phase, Session, message};
use crate::adapter::{Event, ItemUpdate, OpenFailure, Step, TurnEnd};
use crate::model::text::short_id;
use crate::model::{ChatItemBody, NoticeCode, NoticeLevel};
use serde::{Deserialize, Serialize};
use serde_json::json;
use serde_json::value::RawValue;

const PAGE: u32 = 100;
/// Of one history.
const MAX_PAGES: u8 = 10;

/// A turn whose items are read back.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Reading {
    /// As Codex writes it.
    id: String,
    /// How it ended; `None` while it runs.
    end: Option<TurnEnd>,
    /// Codex says the user stopped it.
    interrupted: bool,
    /// The turn that came after it, read next.
    then: Option<Box<Reading>>,
    page: u8,
}

impl Session {
    /// An error of `thread/resume`.
    pub(super) fn resume_failed(&mut self, step: &mut Step, error: &str) {
        let used = self.0.open.conversation.as_ref().is_none_or(|c| c.used);
        let missing = ["no rollout found", "failed to read thread"]
            .iter()
            .any(|words| error.contains(words));
        if missing && !used {
            // Nothing was ever said in it, so a new one loses nothing.
            self.0.open.conversation = None;
            self.0.open.unsettled.clear();
            self.0.unechoed.clear();
            self.0.replaced = true;
            self.start_thread(step);
            return;
        }
        let failure = if missing {
            OpenFailure::Gone
        } else if error.contains("already has an active writer") {
            OpenFailure::InUse
        } else {
            OpenFailure::Tool {
                message: message(error),
            }
        };
        self.fail(step, failure);
    }

    /// One page of the history, newest first, for the instructions that were not confirmed.
    pub(super) fn search_history(&mut self, step: &mut Step, page: u8, cursor: Option<String>) {
        let Some(thread) = self.0.thread.clone() else {
            return;
        };
        let mut params = json!({"threadId": thread, "limit": PAGE, "sortDirection": "desc"});
        if let Some(cursor) = cursor {
            params["cursor"] = json!(cursor);
        }
        self.request(step, Pending::History { page }, "thread/items/list", params);
    }

    pub(super) fn history(&mut self, step: &mut Step, page: u8, result: &RawValue) {
        let Some(history) = wire::read::<History>(result) else {
            return;
        };
        for entry in &history.data {
            let kind = wire::read::<wire::ItemHead>(&entry.item);
            if kind.is_none_or(|head| head.kind != "userMessage") {
                continue;
            }
            let said = wire::read::<wire::UserMessage>(&entry.item);
            if let Some(instruction) = said.and_then(|said| said.client_id)
                && self.0.unechoed.remove(&instruction)
            {
                step.events.push(Event::Accepted { instruction });
            }
        }
        let unsettled = self.0.open.unsettled.iter();
        let left = { unsettled }.any(|id| self.0.unechoed.contains(id));
        if left && page < MAX_PAGES && history.next_cursor.is_some() {
            self.search_history(step, page + 1, history.next_cursor);
        }
    }

    /// Lines are missing: what they could have said is asked for.
    pub(super) fn lost(&mut self, step: &mut Step) {
        let thread = self.0.thread.clone().filter(|_| !self.0.closing);
        let Some(thread) = thread.filter(|_| self.0.phase == Phase::Opened) else {
            return;
        };
        // They may have said that something else holds now.
        self.disown_turns();
        self.0.rights = None;
        self.0.model = None;
        self.0.effort = None;
        let params = json!({"threadId": thread, "includeTurns": false});
        self.request(step, Pending::Read, "thread/read", params);
        let params = json!({"threadId": thread, "limit": 1, "sortDirection": "desc",
            "itemsView": "notLoaded"});
        let pending = Pending::LastTurn {
            open: self.0.turn.clone(),
        };
        self.request(step, pending, "thread/turns/list", params);
    }

    /// Codex waits for the user, and the request that says for what is not here. It is not
    /// guessed at.
    pub(super) fn read_back(&mut self, step: &mut Step, result: &RawValue) {
        let Some(reply) = wire::read::<ThreadStatus>(result) else {
            return;
        };
        if reply.thread.status.active_flags.is_empty() || !self.0.requests.is_empty() {
            return;
        }
        let generation = self.0.open.generation;
        step.events.push(Event::Item(ItemUpdate {
            key: format!("g{generation}/request-lost"),
            turn: self.0.turn.clone(),
            open: false,
            body: ChatItemBody::Notice {
                level: NoticeLevel::Warning,
                code: NoticeCode::RequestLost,
                text: String::new(),
            },
        }));
    }

    /// The newest turn of the thread, and `open`, the one that was running when lines went
    /// missing.
    pub(super) fn last_turn(&mut self, step: &mut Step, open: Option<String>, result: &RawValue) {
        let last = wire::read::<LastTurn>(result).and_then(|reply| reply.data.into_iter().next());
        let Some(last) = last else {
            return;
        };
        let short = short_id(&last.id);
        let known = [&self.0.turn, &self.0.ended, &open];
        let new = !known.into_iter().any(|turn| turn.as_ref() == Some(&short));
        let interrupted = last.status == "interrupted";
        let end = last.end();
        let newest = Reading {
            id: last.id,
            end,
            interrupted,
            ..Reading::default()
        };
        match open {
            Some(open) if open == short => self.read_turn(step, newest, None),
            Some(open) => {
                let reading = Reading {
                    id: self.full_turn(&open),
                    // Over, since a newer one is there; how, is not known.
                    end: Some(TurnEnd::Interrupted),
                    then: new.then(|| Box::new(newest)),
                    ..Reading::default()
                };
                self.read_turn(step, reading, None);
            }
            None if new => {
                self.start_turn(step, &newest.id);
                self.read_turn(step, newest, None);
            }
            None => {}
        }
    }

    fn read_turn(&mut self, step: &mut Step, mut reading: Reading, cursor: Option<String>) {
        let Some(thread) = self.0.thread.clone() else {
            return;
        };
        let mut params = json!({"threadId": thread, "turnId": reading.id, "limit": PAGE});
        if let Some(cursor) = cursor {
            params["cursor"] = json!(cursor);
        }
        reading.page += 1;
        self.request(step, Pending::Items(reading), "thread/items/list", params);
    }

    /// What is over is filled in under the same keys, then the turn ends if it has.
    pub(super) fn turn_read(
        &mut self,
        step: &mut Step,
        reading: Reading,
        result: Option<&RawValue>,
    ) {
        let history = result.and_then(wire::read::<History>).unwrap_or_default();
        for entry in &history.data {
            let status = wire::read::<wire::ItemHead>(&entry.item).and_then(|head| head.status);
            let running = status.as_deref() == Some("inProgress")
                || reading.end.is_none() && entry.completed_at_ms.is_none();
            if !running {
                self.record(step, &entry.turn_id, &entry.item, true);
            }
        }
        if history.next_cursor.is_some() && reading.page < MAX_PAGES {
            self.read_turn(step, reading, history.next_cursor);
            return;
        }
        let turn = short_id(&reading.id);
        if let Some(end) = reading.end
            && self.0.turn.as_ref() == Some(&turn)
        {
            self.end_turn(step, turn, end, reading.interrupted);
        }
        if let Some(next) = reading.then {
            self.start_turn(step, &next.id);
            self.read_turn(step, *next, None);
        }
    }
}
