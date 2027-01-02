//! ACP v1 announces a child from its immediate parent. Only that parent can change its
//! capabilities and state. Session IDs mentioned by tools or messages never grant control.

mod messages;
pub(super) use messages::Directed;

use super::wire::{self, Fields, Update, field};
use super::work::{MAX_ID, Work, line};
use super::{Pending, Phase, Session};
use crate::adapter::{ChatWork, Step, WriteKind};
use crate::model::{NoticeCode, NoticeLevel};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Activity {
    #[default]
    Unconfirmed,
    Running,
    RequiresAction,
    Idle,
    Failed,
    Cancelled,
}

impl Activity {
    fn idle(&self) -> bool {
        matches!(self, Self::Idle | Self::Failed | Self::Cancelled)
    }
}

enum End {
    Cancelled,
    Failed(String),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Subagent {
    pub id: String,
    parent: String,
    title: Option<String>,
    description: Option<String>,
    turn: Option<String>,
    cwd: Option<PathBuf>,
    cancel: bool,
    activity: Activity,
    /// A successful write does not confirm a stop. Keep the child until an idle report.
    pub cancelling: Option<u64>,
}

fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= MAX_ID && !id.contains(char::REPLACEMENT_CHARACTER)
}

fn label(fields: &Fields, key: &str, value: &mut Option<String>) {
    if fields.contains_key(key) {
        *value = field::<String>(fields, key)
            .filter(|s| !s.trim().is_empty())
            .map(|s| line(&s));
    }
}

impl Subagent {
    pub(super) fn name(&self) -> String {
        self.title
            .as_ref()
            .or(self.description.as_ref())
            .cloned()
            .unwrap_or_else(|| line(&format!("하위 작업 {}", self.id)))
    }

    fn can_cancel(&self) -> bool {
        self.cancel && !self.activity.idle() && self.cancelling.is_none()
    }

    pub(super) fn listing(&self, available: bool) -> Option<ChatWork> {
        let status = match self.activity {
            Activity::Idle | Activity::Failed | Activity::Cancelled => return None,
            Activity::Unconfirmed => "상태 확인 안 됨",
            _ if self.cancelling.is_some() => "중단 요청 중",
            Activity::RequiresAction => "답변 대기 중",
            Activity::Running => "",
        };
        let mut command = self.name();
        if let (Some(_), Some(role)) = (&self.title, &self.description)
            && role != &command
        {
            command.push_str(" · ");
            command.push_str(role);
        }
        if !status.is_empty() {
            command = format!("{status} · {command}");
        }
        crate::model::text::cut_end(&mut command, 4096);
        Some(ChatWork {
            id: self.id.clone(),
            command,
            turn: self.turn.clone(),
            subagent: true,
            can_cancel: Some(available && self.can_cancel()),
            process: false,
        })
    }

    /// Omission keeps a field, null clears it. Neither capabilities nor state are merged.
    fn patch(&mut self, fields: &Fields, replaying: bool, turn: Option<&str>) -> Option<End> {
        label(fields, "title", &mut self.title);
        label(fields, "description", &mut self.description);
        if fields.contains_key("cwd") {
            self.cwd = field::<String>(fields, "cwd")
                .filter(|path| path.starts_with('/') && path.len() <= 4096)
                .map(PathBuf::from);
        }
        if replaying {
            return None;
        }
        if fields.contains_key("capabilities") {
            self.cancel = field::<Fields>(fields, "capabilities")
                .and_then(|values| field::<Fields>(&values, "cancel"))
                .is_some();
        }
        if fields.contains_key("state") {
            let state = field::<Fields>(fields, "state").unwrap_or_default();
            let activity = match field::<String>(&state, "state").as_deref() {
                Some("running") => Activity::Running,
                Some("requires_action") => Activity::RequiresAction,
                Some("idle") => match field::<String>(&state, "stopReason").as_deref() {
                    Some("error") => Activity::Failed,
                    Some("cancelled") => Activity::Cancelled,
                    _ => Activity::Idle,
                },
                _ => Activity::Unconfirmed,
            };
            if self.activity.idle() && !activity.idle() {
                self.turn = turn.map(str::to_owned);
            }
            if activity.idle() {
                self.cancelling = None;
            }
            if self.activity != activity {
                self.activity = activity;
                match self.activity {
                    Activity::Failed => {
                        let detail = field::<Fields>(&state, "error")
                            .and_then(|error| field::<String>(&error, "message"))
                            .unwrap_or_default();
                        return Some(End::Failed(super::message(&format!(
                            "하위 작업 실패 · {}\n{detail}",
                            self.name()
                        ))));
                    }
                    Activity::Cancelled => return Some(End::Cancelled),
                    _ => {}
                }
            }
        }
        None
    }
}

impl Work {
    pub(super) fn child(&self, id: &str) -> Option<&Subagent> {
        self.sessions.iter().find(|child| child.id == id)
    }

    /// A cleared working directory inherits the parent's *current* directory.
    pub(super) fn child_folder(&self, id: &str) -> Option<PathBuf> {
        let mut id = id;
        for _ in 0..self.sessions.len() {
            let child = self.child(id)?;
            if let Some(folder) = &child.cwd {
                return Some(folder.clone());
            }
            id = &child.parent;
        }
        None
    }
}

impl Session {
    pub(super) fn session_update(&mut self, step: &mut Step, owner: String, update: Update) {
        if let Update::Subagent(fields) = update {
            self.announce_child(step, owner, fields);
            return;
        }
        let root = owner == self.state.conversation;
        if !root && self.state.work.child(&owner).is_none() {
            return;
        }
        match update {
            Update::SessionMessage(fields) if self.state.phase == Phase::Opened => {
                self.directed_message(step, owner, fields);
            }
            update if root => self.update(step, update),
            Update::Call(call) if self.state.phase == Phase::Opened => {
                self.child_folder = self.state.work.child_folder(&owner);
                self.child_call(step, &owner, *call);
                self.child_folder = None;
            }
            // A child's usage is already included in its parent's. Its commands, modes and
            // prompt output must never be offered as part of the parent's conversation.
            _ => {}
        }
    }

    fn announce_child(&mut self, step: &mut Step, parent: String, fields: Fields) {
        let Some(id) = field::<String>(&fields, "sessionId").filter(|id| valid_id(id)) else {
            return;
        };
        // A load can announce a historical child before the reply. None of the replayed
        // state or capabilities is live. A resume, in contrast, does not replay history.
        let pending = &self.state.pending;
        let replaying = pending.values().any(|p| matches!(p, Pending::Load));
        let root = if !self.state.conversation.is_empty() {
            self.state.conversation.as_str()
        } else if replaying || pending.values().any(|p| matches!(p, Pending::Resume)) {
            self.saved_id()
        } else {
            return;
        };
        let work = &self.state.work;
        if id == root
            || id == parent
            || work.native_id(&id)
            || parent != root && work.child(&parent).is_none()
        {
            return;
        }
        let available = !self.reopening() && !self.state.turns.closing;
        let mut previous = None;
        let at = match work.sessions.iter().position(|child| child.id == id) {
            Some(at) => {
                let before = &work.sessions[at];
                if before.parent != parent {
                    return;
                }
                previous = before.listing(available);
                at
            }
            None => {
                if !self.make_room(step, Some(&parent)) {
                    return;
                }
                self.state.work.sessions.push(Subagent {
                    parent,
                    id: id.clone(),
                    turn: self.state.turns.turn.clone(),
                    ..Subagent::default()
                });
                self.state.work.sessions.len() - 1
            }
        };
        let child = &mut self.state.work.sessions[at];
        let ended = child.patch(&fields, replaying, self.state.turns.turn.as_deref());
        let changed = previous != child.listing(available);
        if let Some(end) = ended {
            self.cancel_child_requests(step, &id);
            self.close_child(step, &id);
            if let End::Failed(text) = end {
                self.notice_at(step, NoticeLevel::Error, NoticeCode::Tool, text);
            }
        }
        if changed && self.state.phase == Phase::Opened {
            self.tell_work(step);
        }
    }

    /// Keep idle children for later delegations until the shared list is full. An idle
    /// ancestor can still announce a grandchild. Never remove the parent of this update.
    pub(super) fn make_room(&mut self, step: &mut Step, parent: Option<&str>) -> bool {
        let work = &self.state.work;
        if !work.full() {
            return true;
        }
        let Some(at) = work.sessions.iter().position(|child| {
            child.activity.idle()
                && Some(child.id.as_str()) != parent
                && !work.sessions.iter().any(|other| other.parent == child.id)
                && !self.child_asking(&child.id)
                && !self.child_calling(&child.id)
        }) else {
            return false;
        };
        let child = self.state.work.sessions.remove(at);
        self.state
            .work
            .messages
            .retain(|msg| !msg.mentions(&child.id));
        self.close_child(step, &child.id);
        true
    }

    pub(super) fn cancel_subagent(&mut self, step: &mut Step, id: &str) {
        if self.state.phase != Phase::Opened || self.reopening() || self.state.turns.closing {
            return;
        }
        if let Some(child) = self
            .state
            .work
            .sessions
            .iter_mut()
            .find(|child| child.id == id)
            && child.can_cancel()
        {
            let line = wire::notification("session/cancel", &json!({"sessionId": id}));
            self.state.writes.push(step, WriteKind::Other, line);
            child.cancelling = step.writes.last().map(|write| write.id);
            self.cancel_child_requests(step, id);
        }
        self.tell_work(step);
    }

    pub(super) fn child_cancel_lost(&mut self, step: &mut Step, id: u64) {
        if let Some(child) = self
            .state
            .work
            .sessions
            .iter_mut()
            .find(|child| child.cancelling == Some(id))
        {
            child.cancelling = None;
            self.tell_work(step);
            self.notice(
                step,
                NoticeCode::Tool,
                "하위 작업에 중단 요청을 보내지 못했습니다.".into(),
            );
        }
    }

    /// A successful close of the parent ends its whole ACP tree. Resuming it starts fresh.
    pub(super) fn closed_subagents(&mut self, step: &mut Step) {
        self.state.work.messages.clear();
        if !self.state.work.sessions.is_empty() {
            for child in std::mem::take(&mut self.state.work.sessions) {
                if !self.state.quiet.over && !self.state.turns.closing {
                    self.cancel_child_requests(step, &child.id);
                }
                self.close_child(step, &child.id);
            }
            if self.state.phase == Phase::Opened {
                self.tell_work(step);
            }
        }
    }
}
