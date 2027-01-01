//! An approval wait ends only when the tool call it was for ends.
//!
//! Claude's PermissionRequest records a digest of its tool call. PostToolUse,
//! PostToolUseFailure and PermissionDenied for the same call remove it, and the wait
//! resumes when none is left. Digests live only in this process and are never stored
//! or logged.
//!
//! A wait may hold a dialog no recorded approval can end. Then it fails closed, even if
//! requests follow, and only a prompt, a finished turn or a lifecycle event can end it.
//! That is the case when no recorded request began the wait (a notification-only wait,
//! a dropped request, or records a daemon restart lost), when a request cannot be keyed,
//! when another requester waits for the user, or when more than [`MAX_KEYS`] distinct
//! approvals are pending.
use crate::{
    model::{AgentTask, Attention},
    service::{apply_event, now_ms},
    state::{AgentEvent, AgentState},
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

/// SHA-256 over (Claude `agent_id` or empty, `tool_name`, canonical `tool_input`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ApprovalKey([u8; 32]);
impl std::fmt::Debug for ApprovalKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApprovalKey(..)")
    }
}

/// What a Claude hook says about an approval wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    /// PermissionRequest: the wait is for this tool call.
    Requested(ApprovalKey),
    /// PostToolUse, PostToolUseFailure or PermissionDenied: this tool call is over.
    Finished(ApprovalKey),
    /// A dialog no recorded approval can end: a request that cannot be keyed, or another
    /// requester that waits for the user.
    Untracked,
}

/// Distinct approvals one wait tracks. More fail closed.
pub(crate) const MAX_KEYS: usize = 64;

/// Key order and whitespace in `tool_input` do not matter.
pub fn key(agent: &str, tool: &str, input: &serde_json::Value) -> ApprovalKey {
    let mut canonical = Vec::new();
    write_canonical(input, &mut canonical);
    let mut hash = Sha256::new();
    for part in [agent.as_bytes(), tool.as_bytes(), &canonical] {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    ApprovalKey(hash.finalize().into())
}

fn write_canonical(value: &serde_json::Value, out: &mut Vec<u8>) {
    use serde_json::Value;
    match value {
        Value::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_unstable_by(|a, b| a.0.cmp(b.0));
            out.push(b'{');
            for (index, (name, item)) in entries.into_iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                write_json(name, out);
                out.push(b':');
                write_canonical(item, out);
            }
            out.push(b'}');
        }
        Value::Array(items) => {
            out.push(b'[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                write_canonical(item, out);
            }
            out.push(b']');
        }
        scalar => write_json(scalar, out),
    }
}

/// Strings and scalars keep serde_json's escaping and number format.
fn write_json(value: &impl serde::Serialize, out: &mut Vec<u8>) {
    serde_json::to_writer(out, value).expect("JSON values serialize into memory");
}

struct Request {
    key: ApprovalKey,
    // Identical concurrent calls each need their own ending.
    count: u32,
    notice: Attention,
}

struct Pending {
    launch: String,
    /// The activity sequence the hook path last saw. Another launch, or any other
    /// change to the task, makes this record stale.
    seq: u64,
    /// A restart or an untracked request can leave older dialogs open. Later
    /// keys still distinguish notifications, but cannot prove the wait is over.
    complete: bool,
    /// At most MAX_KEYS distinct calls, in the order first seen. The last is shown.
    requests: Vec<Request>,
}

impl Pending {
    fn repeat(&mut self, key: ApprovalKey) -> bool {
        let Some(request) = self.requests.iter_mut().find(|r| r.key == key) else {
            return false;
        };
        if let Some(count) = request.count.checked_add(1) {
            request.count = count;
        } else {
            self.complete = false;
        }
        true
    }

    fn remember(&mut self, key: ApprovalKey, notice: Attention) {
        if self.requests.len() == MAX_KEYS {
            self.complete = false;
            self.requests.clear();
        }
        self.requests.push(Request {
            key,
            count: 1,
            notice,
        });
    }

    fn finish(&mut self, key: ApprovalKey, task: &mut AgentTask) -> bool {
        let Some(index) = self.requests.iter().position(|r| r.key == key) else {
            return false;
        };
        let request = &mut self.requests[index];
        request.count -= 1;
        if request.count > 0 {
            return false;
        }
        self.requests.remove(index);
        if index != self.requests.len() {
            return false;
        }
        if let Some(remaining) = self.requests.last_mut() {
            // Reannounce in order while preserving the original request time and text.
            task.activity_seq = task.activity_seq.wrapping_add(1);
            remaining.notice.seq = Some(task.activity_seq);
            task.attention = Some(remaining.notice.clone());
            task.updated_ms = now_ms();
            return true;
        }
        self.complete && apply_event(task, &AgentEvent::OutputResumed, now_ms())
    }
}

/// Per-task pending approvals, held by the agents service.
#[derive(Default)]
pub(crate) struct Approvals(Mutex<HashMap<String, Pending>>);
impl Approvals {
    fn pending(&self) -> MutexGuard<'_, HashMap<String, Pending>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Applies one Claude hook inside its write transaction.
    pub(crate) fn apply(
        &self,
        task: &mut AgentTask,
        launch: &str,
        approval: Option<Approval>,
        events: Vec<AgentEvent>,
    ) -> bool {
        let mut pending = self.pending();
        if matches!(approval, Some(Approval::Untracked))
            || matches!(approval, Some(Approval::Requested(_))) && events.is_empty()
            || pending.get(&task.id).is_some_and(|wait| {
                wait.launch != launch
                    || wait.seq != task.activity_seq
                    || task.state != AgentState::Waiting
            })
        {
            pending.remove(&task.id);
        }
        let mut changed = false;
        for event in events {
            if let AgentEvent::NeedsInput { message } = &event {
                match approval {
                    Some(Approval::Requested(key)) => {
                        let complete = task.state != AgentState::Waiting;
                        if let Some(wait) = pending.get_mut(&task.id) {
                            if wait.repeat(key) {
                                continue;
                            }
                            // Only a known different key always interrupts a snooze.
                            task.attention = None;
                        }
                        changed |= apply_event(task, &event, now_ms());
                        if task.state == AgentState::Waiting
                            && let Some(note) = &task.attention
                        {
                            let wait = pending.entry(task.id.clone()).or_insert_with(|| Pending {
                                launch: launch.into(),
                                seq: task.activity_seq,
                                complete,
                                requests: Vec::new(),
                            });
                            wait.remember(key, note.clone());
                        }
                        continue;
                    }
                    // Claude's permission_prompt can refine the text of an
                    // already recorded dialog. Keep its original identity.
                    None if task.state == AgentState::Waiting => {
                        let Some(note) = task.attention.as_mut().filter(|n| n.kind == "input")
                        else {
                            changed |= apply_event(task, &event, now_ms());
                            continue;
                        };
                        let copy = crate::limits::attention_message(message);
                        if note.message != copy {
                            note.seq.get_or_insert(task.activity_seq);
                            note.message = copy;
                            if let Some(request) = pending
                                .get_mut(&task.id)
                                .and_then(|wait| wait.requests.last_mut())
                            {
                                request.notice = note.clone();
                            }
                            task.updated_ms = now_ms();
                            task.activity_seq = task.activity_seq.wrapping_add(1);
                            changed = true;
                        }
                        continue;
                    }
                    _ => {}
                }
            }
            if event == AgentEvent::OutputResumed {
                if let Some(Approval::Finished(key)) = approval
                    && let Some(wait) = pending.get_mut(&task.id)
                {
                    changed |= wait.finish(key, task);
                }
                continue;
            }
            changed |= apply_event(task, &event, now_ms());
        }
        if task.state != AgentState::Waiting {
            pending.remove(&task.id);
            return changed;
        }
        if let Some(wait) = pending.get_mut(&task.id) {
            wait.seq = task.activity_seq;
        }
        changed
    }
    /// Leaving Waiting by any other path ends the wait's approvals.
    pub(crate) fn forget(&self, id: &str) {
        self.pending().remove(id);
    }
    /// Whether the task has a record, possibly stale. Without one no ending can resume.
    pub(crate) fn has_pending(&self, id: &str) -> bool {
        self.pending()
            .get(id)
            .is_some_and(|wait| !wait.requests.is_empty())
    }
}

#[cfg(test)]
#[path = "approvals_tests.rs"]
mod tests;
