//! The work of a tool that goes on without a turn: its subagents and its timers.

use super::part::{Child, News};
use super::wire::{self, ErrorReply, Update};
use super::{Phase, Session};
use crate::adapter::{ChatWork, Event, Step, WriteKind};
use crate::model::NoticeCode;
use crate::model::text::{cut_end, short_id, visible};
use serde::{Deserialize, Serialize};
use serde_json::json;
use serde_json::value::RawValue;

/// Subagents and timers together.
const MAX_LISTED: usize = 200;
/// An id of the list goes back to the tool, so it is not shortened.
const MAX_ID: usize = 256;
const MAX_LINE: usize = 4 * 1024;
const UNNAMED: &str = "하위 작업";
const NOT_ENDED: &str = "하위 작업을 따로 끝내지 못했습니다. 작업을 끝내면 함께 끝납니다.";
const NOT_ALONE: &str = "이 예약만 따로 끝낼 수 없습니다. 답을 중단하거나 작업을 끝내면 예약과 배경 \
                         명령이 모두 끝납니다.";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Entry {
    id: String,
    /// As it is shown.
    command: String,
    /// The turn in which it was first known.
    turn: Option<String>,
}

/// A `session/close` of a subagent that has no reply yet.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Ending {
    request: u64,
    id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Work {
    /// Both in the order they became known.
    agents: Vec<Entry>,
    timers: Vec<Entry>,
    ending: Vec<Ending>,
}

impl Work {
    fn full(&self) -> bool {
        self.agents.len() + self.timers.len() >= MAX_LISTED
    }
}

/// A line of the list: what a tool did, written out.
pub(super) fn line(text: &str) -> String {
    let mut text = visible(text);
    cut_end(&mut text, MAX_LINE);
    text
}

impl Session {
    pub(super) fn tell_work(&self, step: &mut Step) {
        let work = &self.state.work;
        let listed = work.agents.iter().chain(&work.timers);
        let listed = listed.map(|entry| ChatWork {
            id: entry.id.clone(),
            command: entry.command.clone(),
            turn: entry.turn.clone(),
            process: false,
        });
        step.events.push(Event::Work(Some(listed.collect())));
    }

    /// A notification of the tool's own, which may be of a subagent.
    pub(super) fn child_news(&mut self, step: &mut Step, method: &str, params: &RawValue) {
        if self.state.phase != Phase::Opened {
            return;
        }
        let Some(Child { of, id, news }) = self.part.child(method, params) else {
            return;
        };
        if of != self.state.conversation {
            return;
        }
        match news {
            News::Runs { title } => self.runs(step, id, &title),
            News::Over => {
                if self.over(step, &id) {
                    self.tell_work(step);
                }
            }
            // Its text and thoughts are not shown.
            News::Update(update) => {
                if let Some(Update::Call(call)) = wire::update_of(&update) {
                    self.child_call(step, &short_id(&id), *call);
                }
            }
        }
    }

    fn runs(&mut self, step: &mut Step, id: String, title: &str) {
        let title = if title.is_empty() { UNNAMED } else { title };
        let command = line(title);
        let turn = self.state.turns.turn.clone();
        let work = &mut self.state.work;
        let full = work.full();
        match work.agents.iter_mut().find(|agent| agent.id == id) {
            Some(agent) if agent.command == command => return,
            Some(agent) => agent.command = command,
            None if id.len() > MAX_ID || full => return,
            None => work.agents.push(Entry { id, command, turn }),
        }
        self.tell_work(step);
    }

    /// Closes the cards and calls of a subagent. Returns whether it was listed.
    fn over(&mut self, step: &mut Step, id: &str) -> bool {
        self.close_child(step, &short_id(id));
        let before = self.state.work.agents.len();
        self.state.work.agents.retain(|agent| agent.id != id);
        before != self.state.work.agents.len()
    }

    /// Writes a `session/close` for each subagent. Returns whether there was one.
    pub(super) fn close_subagents(&mut self, step: &mut Step) -> bool {
        let ids: Vec<String> = self
            .state
            .work
            .agents
            .iter()
            .map(|a| a.id.clone())
            .collect();
        for id in &ids {
            self.close_session(step, id);
        }
        !ids.is_empty()
    }

    /// Returns the number of the request.
    fn close_session(&mut self, step: &mut Step, id: &str) -> u64 {
        self.state.last_request += 1;
        let request = self.state.last_request;
        let line = wire::request(request, "session/close", &json!({"sessionId": id}));
        self.state.writes.push(step, WriteKind::Other, line);
        request
    }

    /// The conversation was closed after its subagents: none of them is left.
    pub(super) fn subagents_over(&mut self, step: &mut Step) {
        let ids: Vec<String> = self
            .state
            .work
            .agents
            .iter()
            .map(|a| a.id.clone())
            .collect();
        let mut listed = false;
        for id in &ids {
            listed |= self.over(step, id);
        }
        if listed {
            self.tell_work(step);
        }
    }

    pub(super) fn end_work(&mut self, step: &mut Step, id: String) {
        let work = &self.state.work;
        let listed = |all: &[Entry]| all.iter().any(|entry| entry.id == id);
        if self.state.phase == Phase::Opened && listed(&work.agents) {
            let request = self.close_session(step, &id);
            self.state.work.ending.push(Ending { request, id });
        } else if self.state.phase == Phase::Opened && listed(&work.timers) {
            // A `session/cancel` at rest ends every timer and background command, and one on
            // its way to the tool too.
            let alone = work.timers.len() == 1
                && self.state.turns.turn.is_none()
                && !self.waiting()
                && !self.compacting()
                && !self.has_command();
            if alone {
                let params = json!({"sessionId": self.state.conversation});
                let line = wire::notification("session/cancel", &params);
                self.state.writes.push(step, WriteKind::Other, line);
            } else {
                self.tell_work(step);
                self.notice(step, NoticeCode::Tool, NOT_ALONE.into());
            }
        } else {
            self.tell_work(step);
        }
    }

    /// The reply to closing a subagent. `false` when `request` is not one. How it ended is told
    /// by the tool's notification.
    pub(super) fn work_answered(
        &mut self,
        step: &mut Step,
        request: u64,
        reply: &Result<Box<RawValue>, ErrorReply>,
    ) -> bool {
        let ending = &self.state.work.ending;
        let Some(at) = ending.iter().position(|ending| ending.request == request) else {
            return false;
        };
        let Ending { id, .. } = self.state.work.ending.remove(at);
        let mut agents = self.state.work.agents.iter();
        if reply.is_err() && agents.any(|agent| agent.id == id) {
            self.tell_work(step);
            self.notice(step, NoticeCode::Tool, NOT_ENDED.into());
        }
        true
    }

    /// The calls that go on after their turn: id, line and turn.
    pub(super) fn keep_timers(&mut self, step: &mut Step, calls: Vec<(String, String, String)>) {
        let mut listed = false;
        for (id, command, turn) in calls {
            if !self.state.work.full() {
                let turn = Some(turn);
                self.state.work.timers.push(Entry { id, command, turn });
                listed = true;
            }
        }
        if listed {
            self.tell_work(step);
        }
    }

    /// The call of a timer is over. `false` when `id` is none.
    pub(super) fn timer_over(&mut self, step: &mut Step, id: &str) -> bool {
        let before = self.state.work.timers.len();
        self.state.work.timers.retain(|timer| timer.id != id);
        let was = before != self.state.work.timers.len();
        if was {
            self.tell_work(step);
        }
        was
    }

    /// The process ends, and all of it with that.
    pub(super) fn drop_work(&mut self, step: &mut Step) {
        let work = std::mem::take(&mut self.state.work);
        if !work.agents.is_empty() || !work.timers.is_empty() {
            self.tell_work(step);
        }
    }
}
