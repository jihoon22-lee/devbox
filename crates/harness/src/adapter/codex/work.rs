//! Interrupt, compaction and the commands that run on after their turn.

use super::wire::{self, Terminals};
use super::{MAX_MESSAGE, Pending, Phase, Session, message};
use crate::adapter::{ChatWork, Event, Step};
use crate::model::ItemStatus;
use crate::model::text::{cut_end, short_id, visible};
use serde::{Deserialize, Serialize};
use serde_json::json;
use serde_json::value::RawValue;

/// Of one list of background terminals.
const MAX_PAGES: u8 = 10;
const MAX_TERMINALS: usize = 500;

/// A command that runs on, as the user is told of it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Background {
    pub(super) process: String,
    pub(super) command: String,
}

/// One entry of `thread/backgroundTerminals/list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Terminal {
    item: String,
    #[serde(flatten)]
    background: Background,
}

/// What is read of the list so far.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Listing {
    /// The turn the user interrupted: its commands are ended.
    interrupted: Option<String>,
    seen: Vec<Terminal>,
    page: u8,
}

impl Session {
    pub(super) fn interrupt(&mut self, step: &mut Step, turn: String) {
        if self.0.phase != Phase::Opened {
            return;
        }
        let Some(thread) = self.0.thread.clone() else {
            return;
        };
        let params = json!({"threadId": thread, "turnId": self.full_turn(&turn)});
        self.request(step, Pending::Interrupt { turn }, "turn/interrupt", params);
    }

    /// The turn id as Codex wrote it.
    pub(super) fn full_turn(&self, turn: &str) -> String {
        let long = self.0.long_turn.as_deref();
        let long = long.filter(|long| short_id(long) == turn);
        long.unwrap_or(turn).to_owned()
    }

    pub(super) fn compact(&mut self, step: &mut Step) {
        let thread = self.0.thread.clone().filter(|_| !self.0.closing);
        let Some(thread) = thread.filter(|_| self.0.phase == Phase::Opened) else {
            step.events.push(Event::CompactFailed {
                message: String::new(),
            });
            return;
        };
        self.0.compacts += 1;
        self.0.compact_behind = !self.0.awaiting.is_empty();
        let params = json!({"threadId": thread});
        self.request(step, Pending::Compact, "thread/compact/start", params);
    }

    /// One compaction will not come.
    pub(super) fn compact_failed(&mut self, step: &mut Step, error: &str) {
        if self.0.compacts > 0 {
            self.0.compacts -= 1;
            step.events.push(Event::CompactFailed {
                message: message(error),
            });
        }
    }

    pub(super) fn end_work(&mut self, step: &mut Step, work: String) {
        if self.0.phase == Phase::Opened {
            self.terminate(
                step,
                None,
                Background {
                    process: work,
                    command: String::new(),
                },
            );
        }
    }

    /// `item` is one that was ended for an interrupt, and is work after all if that fails.
    fn terminate(&mut self, step: &mut Step, item: Option<String>, work: Background) {
        let Some(thread) = self.0.thread.clone() else {
            return;
        };
        let params = json!({"threadId": thread, "processId": work.process});
        let pending = Pending::Terminate { item, work };
        let method = "thread/backgroundTerminals/terminate";
        self.request(step, pending, method, params);
    }

    pub(super) fn terminated(
        &mut self,
        step: &mut Step,
        item: Option<String>,
        work: Background,
        reply: Result<Box<RawValue>, String>,
    ) {
        let ended = reply
            .ok()
            .and_then(|reply| wire::read::<wire::Terminated>(&reply));
        if ended.is_some_and(|reply| reply.terminated) {
            return;
        }
        let item = item.and_then(|key| self.0.items.get_mut(&key));
        if let Some(item) = item {
            item.background = Some(work);
            self.tell_work(step);
        }
    }

    /// After a gap: a list that was out may be lost, and so may the end of a command.
    pub(super) fn ask_work_again(&mut self, step: &mut Step) {
        let mut asked = false;
        let mut interrupted = None;
        self.0.pending.retain(|_, pending| match pending {
            Pending::Terminals(listing) => {
                asked = true;
                interrupted = interrupted.take().or(listing.interrupted.take());
                false
            }
            _ => true,
        });
        if asked || !self.ended_commands().is_empty() {
            self.ask_work(step, interrupted);
        }
    }

    pub(super) fn ask_work(&mut self, step: &mut Step, interrupted: Option<String>) {
        let listing = Listing {
            interrupted,
            ..Listing::default()
        };
        self.list_work(step, listing, None);
    }

    fn list_work(&mut self, step: &mut Step, mut listing: Listing, cursor: Option<String>) {
        let Some(thread) = self.0.thread.clone() else {
            return;
        };
        let mut params = json!({"threadId": thread});
        if let Some(cursor) = cursor {
            params["cursor"] = json!(cursor);
        }
        listing.page += 1;
        let method = "thread/backgroundTerminals/list";
        self.request(step, Pending::Terminals(listing), method, params);
    }

    pub(super) fn work_listed(
        &mut self,
        step: &mut Step,
        mut listing: Listing,
        reply: Result<Box<RawValue>, String>,
    ) {
        let reply = reply.ok().and_then(|reply| wire::read::<Terminals>(&reply));
        let Some(reply) = reply else {
            self.close_commands(step);
            step.events.push(Event::Work(None));
            return;
        };
        for entry in reply.data {
            if listing.seen.len() == MAX_TERMINALS {
                break;
            }
            let mut command = visible(&entry.command);
            cut_end(&mut command, MAX_MESSAGE);
            listing.seen.push(Terminal {
                item: short_id(&entry.item_id),
                background: Background {
                    process: short_id(&entry.process_id),
                    command,
                },
            });
        }
        let more = reply.next_cursor.is_some();
        if more && listing.page < MAX_PAGES && listing.seen.len() < MAX_TERMINALS {
            self.list_work(step, listing, reply.next_cursor);
            return;
        }
        let mut ending = Vec::new();
        let open = self.ended_commands();
        for (key, item) in &open {
            // Item ids start over in every turn, so only the process id names one for sure.
            let claimed = |process: &String| {
                let mut others = open.iter().filter_map(|(_, item)| item.process.as_ref());
                others.any(|other| other == process)
            };
            let found = listing.seen.iter().find(|terminal| match &item.process {
                Some(process) => *process == terminal.background.process,
                None => {
                    key.ends_with(&format!("/{}", terminal.item))
                        && !claimed(&terminal.background.process)
                }
            });
            let key = key.clone();
            match found {
                Some(terminal) => {
                    let work = terminal.background.clone();
                    let stopped = listing.interrupted.as_ref() == Some(&item.turn);
                    if stopped && item.process.is_some() {
                        ending.push((key, work));
                    } else if let Some(item) = self.0.items.get_mut(&key) {
                        item.background = Some(work);
                    }
                }
                // What was not read to the end may hold it.
                None if more => {}
                None => self.close_item(step, key),
            }
        }
        for (key, work) in ending {
            if let Some(item) = self.0.items.get_mut(&key) {
                item.background = None;
            }
            self.terminate(step, Some(key), work);
        }
        self.tell_work(step);
    }

    /// The open commands whose turn is over.
    fn ended_commands(&self) -> Vec<(String, super::OpenItem)> {
        let running = self.0.turn.as_ref();
        self.0
            .items
            .iter()
            .filter(|(_, item)| item.command && Some(&item.turn) != running)
            .map(|(key, item)| (key.clone(), item.clone()))
            .collect()
    }

    fn close_item(&mut self, step: &mut Step, key: String) {
        self.0.items.remove(&key);
        step.events.push(Event::Closed {
            key,
            status: ItemStatus::Stopped,
        });
    }

    fn close_commands(&mut self, step: &mut Step) {
        for (key, _) in self.ended_commands() {
            self.close_item(step, key);
        }
    }

    pub(super) fn tell_work(&mut self, step: &mut Step) {
        let work = self
            .0
            .items
            .values()
            .filter_map(|item| {
                let background = item.background.as_ref()?;
                Some(ChatWork {
                    can_cancel: None,
                    subagent: false,
                    id: background.process.clone(),
                    command: background.command.clone(),
                    turn: Some(item.turn.clone()),
                    process: true,
                })
            })
            .collect();
        step.events.push(Event::Work(Some(work)));
    }
}
