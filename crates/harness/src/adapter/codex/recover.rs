//! Reopening a conversation, and reading back what lines that are missing said.

use super::wire::{self, History, LastTurn, ThreadStatus};
use super::{Pending, Phase, Session, State, message};
use crate::adapter::{Event, ItemUpdate, OpenFailure, Step, TurnEnd};
use crate::model::text::short_id;
use crate::model::{ChatItemBody, NoticeCode, NoticeLevel};
use serde::{Deserialize, Serialize};
use serde_json::json;
use serde_json::value::RawValue;
use std::time::Duration;

const PAGE: u32 = 100;
/// For the second try of a page that did not fit in a line.
const SMALL_PAGE: u32 = 10;
/// Of one history.
const MAX_PAGES: u8 = 10;
/// A daemon that the terminal's Codex leaves behind keeps the thread for about a minute. It is
/// asked for this often, and this many times more.
pub(super) const ASK_AGAIN: Duration = Duration::from_secs(5);
const ASKED_AGAIN: u8 = 18;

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
    /// The second and last try of a page that did not fit.
    small: bool,
    /// Where the page that is out begins.
    cursor: Option<String>,
}

/// What was known when lines went missing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Gap {
    /// The turn that was running.
    open: Option<String>,
    ended: Option<String>,
    /// Compactions asked for whose turn had not been seen.
    compacts: u32,
    /// The last turn of a reopened thread was not yet known, so what is over counts as old.
    blind: bool,
}

fn page_of(small: bool) -> u32 {
    if small { SMALL_PAGE } else { PAGE }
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
        let held = error.contains("already has an active writer");
        if held && self.may_wait() {
            if self.0.asked_again == 0 {
                step.events.push(Event::OpenWaits);
            }
            self.0.held = true;
            return;
        }
        let failure = if missing {
            OpenFailure::Gone
        } else if held {
            OpenFailure::InUse
        } else {
            OpenFailure::Tool {
                message: message(error),
            }
        };
        self.fail(step, failure);
    }

    /// Only a thread the terminal had last is worth waiting for: another holder keeps it.
    fn may_wait(&self) -> bool {
        let State {
            open,
            phase,
            closing,
            asked_again,
            ..
        } = &self.0;
        open.from_terminal && *phase == Phase::Opening && !closing && *asked_again < ASKED_AGAIN
    }

    /// The thread was refused and is asked for again after [`ASK_AGAIN`].
    pub(super) fn waits_for_thread(&self) -> bool {
        self.0.held && self.may_wait()
    }

    pub(super) fn resume_again(&mut self, step: &mut Step) {
        if self.waits_for_thread() {
            self.0.held = false;
            self.0.asked_again += 1;
            self.start_thread(step);
        }
    }

    /// One page of the history, newest first, for the instructions that were not confirmed.
    pub(super) fn search_history(
        &mut self,
        step: &mut Step,
        page: u8,
        small: bool,
        cursor: Option<String>,
    ) {
        let Some(thread) = self.0.thread.clone() else {
            return;
        };
        let mut params = json!({"threadId": thread, "limit": page_of(small),
            "sortDirection": "desc", "deferImages": true});
        if let Some(cursor) = &cursor {
            params["cursor"] = json!(cursor);
        }
        let pending = Pending::History {
            page,
            small,
            cursor,
        };
        self.request(step, pending, "thread/items/list", params);
    }

    pub(super) fn history(&mut self, step: &mut Step, page: u8, small: bool, result: &RawValue) {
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
            self.search_history(step, page + 1, small, history.next_cursor);
        }
    }

    /// Lines are missing. What they may have changed is not trusted any more, and what they
    /// could have said is asked for.
    pub(super) fn lost(&mut self, step: &mut Step) {
        let thread = self.0.thread.clone().filter(|_| !self.0.closing);
        let Some(thread) = thread.filter(|_| self.0.phase == Phase::Opened) else {
            return;
        };
        self.distrust(step);

        // One recovery at a time: an unfinished one may have lost its own replies, so it is
        // replaced, not waited for.
        let mut blind = self.0.blind;
        let mut searching = false;
        self.0.pending.retain(|_, pending| match pending {
            Pending::Read | Pending::LastTurn(_) | Pending::Items(_) => false,
            Pending::Newest => {
                blind = true;
                false
            }
            Pending::History { .. } => {
                searching = true;
                false
            }
            _ => true,
        });
        let params = json!({"threadId": thread, "includeTurns": false});
        self.request(step, Pending::Read, "thread/read", params);
        let params = json!({"threadId": thread, "limit": 1, "sortDirection": "desc",
            "itemsView": "notLoaded"});
        // What an earlier gap knew holds until a run has finished: a turn that ended between the
        // two is still read back.
        let mut gap = self.0.gap.take().unwrap_or_else(|| Gap {
            ended: self.0.ended.clone(),
            ..Gap::default()
        });
        gap.open = gap.open.or_else(|| self.0.turn.clone());
        gap.compacts = self.0.compacts;
        gap.blind |= blind;
        self.0.gap = Some(gap.clone());
        self.request(step, Pending::LastTurn(gap), "thread/turns/list", params);
        self.0.blamed = None;
        if searching {
            self.search_history(step, 1, false, None);
        }
        self.ask_work_again(step);
    }

    /// A reply to a request that is not out. That of a blamed page shows that the line which
    /// was too long was another one, so what it said is asked for.
    pub(super) fn unasked_reply(&mut self, step: &mut Step, id: u64) {
        if self.0.blamed == Some(id) {
            self.lost(step);
        }
    }

    /// What lines that are missing may have changed is not trusted any more.
    pub(super) fn distrust(&mut self, step: &mut Step) {
        self.disown_turns();
        self.forget_settings();
        self.doubt_changes(step);
    }

    /// A line was too long to be read. A page that is out is taken to be that line: it is asked
    /// for once more in small, then given up.
    pub(super) fn too_long(&mut self, step: &mut Step) {
        let mut pending = self.0.pending.iter();
        let page = pending
            .find(|(_, pending)| matches!(pending, Pending::Items(_) | Pending::History { .. }));
        let page = page.map(|(id, _)| *id).filter(|_| !self.0.closing);
        let blamed = page;
        let page = page.and_then(|id| self.0.pending.remove(&id));
        // It may have been another line than the page, so this is a gap either way.
        if page.is_some() {
            self.distrust(step);
            self.0.blamed = blamed;
        }
        match page {
            Some(Pending::Items(mut reading)) if !reading.small => {
                reading.small = true;
                let cursor = reading.cursor.clone();
                self.read_turn(step, reading, cursor);
            }
            // The turn still ends as the list of turns said.
            Some(Pending::Items(reading)) => self.turn_read(step, reading, None),
            Some(Pending::History {
                page,
                small: false,
                cursor,
            }) => self.search_history(step, page, true, cursor),
            Some(_) => {}
            None => self.lost(step),
        }
    }

    /// A change of a file may have been replaced by one that was not seen, so no card may
    /// offer what is kept until Codex says it again.
    pub(super) fn doubt_changes(&mut self, step: &mut Step) {
        let mut doubted = Vec::new();
        for (key, item) in &mut self.0.items {
            if let Some(changes) = item.changes.as_mut().filter(|changes| changes.whole) {
                changes.whole = false;
                doubted.push(key.clone());
            }
        }
        for key in doubted {
            self.ask_again(step, &key);
        }
    }

    /// The last turn of a reopened thread is old: a gap must not tell it again as a new one.
    pub(super) fn know_last_turn(&mut self, step: &mut Step, told: Option<String>) {
        if let Some(turn) = told {
            self.0.ended = Some(short_id(&turn));
            return;
        }
        let Some(thread) = self.0.thread.clone() else {
            return;
        };
        let params = json!({"threadId": thread, "limit": 1, "sortDirection": "desc",
            "itemsView": "notLoaded"});
        self.request(step, Pending::Newest, "thread/turns/list", params);
    }

    pub(super) fn newest(&mut self, result: &RawValue) {
        let last = wire::read::<LastTurn>(result).and_then(|reply| reply.data.into_iter().next());
        if let Some(last) = last
            && self.0.turn.is_none()
            && self.0.ended.is_none()
        {
            // With an instruction out, the newest turn may be the one that answers it.
            if self.0.awaiting.is_empty() {
                self.0.ended = Some(short_id(&last.id));
            } else {
                self.0.blind = true;
            }
        }
    }

    /// A line that names a turn while the list of turns is out: that turn may have started in a
    /// line that is missing. The end and the output of a command come at any time, so they say
    /// nothing about it.
    pub(super) fn live_line(&mut self, step: &mut Step, method: &str, params: &RawValue) {
        let telling = match method {
            "item/completed" => wire::read::<wire::ItemNotice>(params)
                .and_then(|notice| wire::read::<wire::ItemHead>(&notice.item))
                .is_some_and(|head| head.kind != "commandExecution"),
            "item/started"
            | "item/agentMessage/delta"
            | "item/plan/delta"
            | "item/reasoning/summaryTextDelta"
            | "item/fileChange/patchUpdated"
            | "turn/plan/updated"
            | "turn/completed" => true,
            _ => false,
        };
        if !telling {
            return;
        }
        let named = wire::read::<wire::Named>(params)
            .and_then(|line| line.turn_id.or_else(|| line.turn.map(|turn| turn.id)));
        if let Some(turn) = named {
            self.live_turn(step, &turn);
        }
    }

    /// `id` as Codex wrote it.
    pub(super) fn live_turn(&mut self, step: &mut Step, id: &str) {
        let turn = Some(short_id(id));
        let gap = self.0.pending.values().find_map(|pending| match pending {
            Pending::LastTurn(gap) => Some(gap),
            _ => None,
        });
        let Some(gap) = gap else {
            return;
        };
        let known = gap.open == turn
            || gap.ended == turn
            || self
                .0
                .items
                .values()
                .any(|item| Some(&item.turn) == turn.as_ref());
        if !known {
            self.guess_turn(step, id);
        }
    }

    /// A turn whose start was not seen may not be the answer that is waited for, so the first
    /// such guess does not use up the wait: the answer's own turn is still the user's.
    fn guess_turn(&mut self, step: &mut Step, id: &str) {
        let awaiting = self.0.awaiting.clone();
        self.start_turn(step, id);
        if !self.0.guessed && self.0.awaiting.is_empty() && !awaiting.is_empty() {
            self.0.awaiting = awaiting;
            self.0.guessed = true;
        }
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

    /// The newest turn of the thread, set against what was known when lines went missing.
    pub(super) fn last_turn(&mut self, step: &mut Step, gap: Gap, result: &RawValue) {
        let last = wire::read::<LastTurn>(result).and_then(|reply| reply.data.into_iter().next());
        let Some(last) = last else {
            self.finish_gap();
            return;
        };
        let short = Some(short_id(&last.id));
        // Not what is held now: a turn that a later line started is still read back.
        let new = gap.open != short && gap.ended != short;
        let interrupted = last.status == "interrupted";
        let end = last.end();
        let over = end.is_some();
        let newest = Reading {
            id: last.id,
            end,
            interrupted,
            ..Reading::default()
        };
        let old = gap.blind && gap.open.is_none() && gap.ended.is_none() && over;
        match gap.open {
            _ if old && self.0.turn != short && self.0.ended != short => {
                if self.0.ended.is_none() {
                    self.0.ended = short;
                }
            }
            Some(open) if Some(&open) == short.as_ref() => self.read_turn(step, newest, None),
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
                self.guess_turn(step, &newest.id);
                self.read_turn(step, newest, None);
            }
            None => {}
        }
        // Nothing runs, so a compaction that was asked for before the gap is over or will not
        // be told. The next turn is not taken for it.
        if over {
            for _ in 0..gap.compacts.min(self.0.compacts) {
                self.compact_failed(step, "");
            }
        }
        self.finish_gap();
    }

    /// The run of a recovery is over once no page of it is out.
    fn finish_gap(&mut self) {
        let mut pending = self.0.pending.values();
        if !pending.any(|pending| matches!(pending, Pending::Items(_))) {
            self.0.gap = None;
        }
    }

    fn read_turn(&mut self, step: &mut Step, mut reading: Reading, cursor: Option<String>) {
        let Some(thread) = self.0.thread.clone() else {
            return;
        };
        let mut params = json!({"threadId": thread, "turnId": reading.id,
            "limit": page_of(reading.small), "deferImages": true});
        if let Some(cursor) = &cursor {
            params["cursor"] = json!(cursor);
        }
        reading.cursor = cursor;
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
            self.guess_turn(step, &next.id);
            self.read_turn(step, *next, None);
        }
        self.finish_gap();
    }
}
