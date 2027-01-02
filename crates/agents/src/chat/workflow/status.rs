//! A turn is a result only when the tool ended the very turn that took this
//! instruction. A process exit, an idle summary or a late UI acknowledgement
//! cannot supply that evidence.
use super::{WorkStatus, eligible};
use crate::{
    AgentTask, AgentsError, AgentsService,
    chat::{
        model::{ChatFailure, ChatProcess, InstructionState, OpenTurn},
        store::{self as chats, ChatRow, InstructionRow, ReadChat},
    },
    service::Result,
    state::AgentState,
    store,
};
use WorkStatus::*;
use devbox_harness::{
    adapter::{ChatContent, TurnBy, TurnEnd},
    model::ChatItemBody,
};
use devbox_protocol::Internal;
use rusqlite::{OptionalExtension, Transaction, params};
use sha2::{Digest, Sha256};

pub(in crate::chat) fn ended(
    tx: &Transaction<'_>,
    chat: &ChatRow,
    open: &OpenTurn,
    end: &TurnEnd,
    at_ms: i64,
) -> rusqlite::Result<()> {
    let outcome = if open.by != TurnBy::User {
        "unconfirmed"
    } else if chat.record.stopping.is_some() || chat.record.interrupting {
        "stopped"
    } else {
        match end {
            TurnEnd::Completed => "completed",
            TurnEnd::Failed { .. } => "failed",
            TurnEnd::Interrupted => "stopped",
            TurnEnd::Quiet => "unconfirmed",
        }
    };
    let usage = outcome == "failed"
        && matches!(
            end,
            TurnEnd::Failed {
                reason: devbox_harness::adapter::FailReason::UsageLimit,
                ..
            }
        );
    tx.prepare_cached(
        "UPDATE agents_replay_turns SET outcome=?4,ended_ms=?5,
            quota_reached=CASE WHEN ?6 THEN quota_reached ELSE 0 END,
            reset_ms=CASE WHEN ?6 AND quota_reached=1 AND reset_ms>?5 THEN reset_ms END
          WHERE chat=?1 AND generation=?2 AND turn=?3 AND outcome IS NULL",
    )?
    .execute(params![
        chat.id,
        chat.generation,
        open.id,
        outcome,
        at_ms,
        usage
    ])?;
    Ok(())
}

pub(in crate::chat) fn delivery_state(
    tx: &Transaction<'_>,
    id: &str,
    state: InstructionState,
) -> rusqlite::Result<InstructionState> {
    if state == InstructionState::Queued
        && tx
            .prepare_cached("SELECT 1 FROM agents_workflow_receipts WHERE instruction=?1")?
            .exists([id])?
    {
        return Ok(InstructionState::Refused);
    }
    Ok(state)
}

fn usable(task: &AgentTask, chat: &ChatRow) -> bool {
    !matches!(task.state, AgentState::Closed | AgentState::Failed)
        && matches!(chat.record.process, ChatProcess::Starting | ChatProcess::On)
        && chat.record.failure.is_none()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Observed,
    First,
    FollowUp,
}

fn receipt(
    tx: &Transaction<'_>,
    task: &AgentTask,
    chat: &ChatRow,
    row: InstructionRow,
    source: Source,
) -> rusqlite::Result<WorkStatus> {
    let Some(stored) = row.stored else {
        return Ok(Unconfirmed);
    };
    if stored.by_parent {
        return Ok(Unconfirmed);
    }
    let guard = tx
        .prepare_cached(
            "SELECT generation,content_hash FROM agents_workflow_receipts WHERE instruction=?1",
        )?
        .query_row([&row.id], |r| {
            Ok((r.get::<_, u32>(0)?, r.get::<_, String>(1)?))
        })
        .optional()?;
    // An edit keeps its request ID and may even restore the exact original
    // text. Neither it nor an unrelated manual request can acknowledge a claim.
    if source == Source::First
        && (row.version != 1
            || guard.is_some()
            || !matches!(&stored.content, ChatContent::Text { text, images }
            if !text.is_empty() && *text == task.prompt && images.is_empty())
            || row.hash != chats::content_hash(&stored.content, &crate::SubmitHow::Send)?)
    {
        return Ok(Unconfirmed);
    }
    if source == Source::FollowUp && guard.is_none() {
        return Ok(Unconfirmed);
    }
    if let Some((generation, hash)) = &guard
        && (row.version != 1
            || hash != &row.hash
            || hash != &chats::content_hash(&stored.content, &crate::SubmitHow::Queue)?
            || stored.sent_with.as_ref().map(|(g, _)| g) != Some(generation))
    {
        return Ok(Unconfirmed);
    }
    let active = usable(task, chat);
    match row.state {
        InstructionState::Withdrawn => return Ok(Unknown),
        InstructionState::Refused => return Ok(Failure),
        InstructionState::Unknown => return Ok(Unconfirmed),
        InstructionState::Queued if guard.is_some() => return Ok(Unconfirmed),
        InstructionState::Queued if task.state == AgentState::Failed => return Ok(Failure),
        InstructionState::Queued if chat.record.paused.is_some() => return Ok(Unknown),
        InstructionState::Queued | InstructionState::Sending => {
            return Ok(if active { Running } else { Unconfirmed });
        }
        InstructionState::Accepted => {}
    }
    let Some(item) = chats::item(tx, &task.id, &format!("i:{}", row.id))? else {
        return Ok(Unconfirmed);
    };
    if source != Source::Observed
        && (stored.sent_with.is_none()
            || !matches!((&stored.content, &item.stored.item),
            (ChatContent::Text { text, images }, ChatItemBody::User {text: actual,images: shown,..})
            if text == actual && images.is_empty() && shown.is_empty()))
    {
        return Ok(Unconfirmed);
    }
    if item.open
        || item.stored.by_parent
        || !matches!(&item.stored.item, ChatItemBody::User { instruction: Some(request), .. } if *request == row.id)
        || stored
            .sent_with
            .is_some_and(|(generation, _)| generation != item.stored.generation)
    {
        return Ok(Unconfirmed);
    }
    let current = active && chat.generation == item.stored.generation;
    let Some(turn) = item.stored.turn else {
        let waiting = current
            && !chat.record.lost_turn
            && chat.record.awaiting_turn.as_ref() == Some(&row.id);
        return Ok(if waiting { Running } else { Unconfirmed });
    };
    let proof = tx
        .prepare_cached(
            "SELECT outcome,through_change FROM agents_replay_turns
           WHERE chat=?1 AND generation=?2 AND turn=?3 AND opened_change<?4",
        )?
        .query_row(
            params![task.id, item.stored.generation, turn, item.change],
            |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<u64>>(1)?)),
        )
        .optional()?;
    let Some((outcome, through)) = proof else {
        return Ok(Unconfirmed);
    };
    Ok(match outcome.as_deref() {
        Some("completed") if through.is_some_and(|end| end >= item.change) => Success,
        Some("failed") => Failure,
        Some("stopped") => Unknown,
        None if current && chat.record.turn.as_ref().is_some_and(|t| t.id == turn) => Running,
        _ => Unconfirmed,
    })
}

pub(super) fn latest(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<String>> {
    tx.prepare_cached(
        "SELECT id FROM agents_instructions INDEXED BY agents_instructions_by_chat
         WHERE chat=?1 AND id IS NOT NULL ORDER BY rowid DESC LIMIT 1",
    )?
    .query_row([id], |row| row.get(0))
    .optional()
}

pub(super) fn settled(
    tx: &Transaction<'_>,
    task: &AgentTask,
    chat: &ChatRow,
) -> rusqlite::Result<bool> {
    if latest(tx, &task.id)?.is_none() {
        return Ok(chat.record.sends == 0);
    }
    Ok(matches!(
        status(tx, task, chat, Which::Latest)?,
        Success | Failure
    ))
}

enum Which {
    Latest,
    First,
    Request(String),
    FollowUp(String),
}

fn status(
    tx: &Transaction<'_>,
    task: &AgentTask,
    chat: &ChatRow,
    which: Which,
) -> rusqlite::Result<WorkStatus> {
    let source = match &which {
        Which::First => Source::First,
        Which::FollowUp(_) => Source::FollowUp,
        Which::Latest | Which::Request(_) => Source::Observed,
    };
    let id = match which {
        Which::Latest => {
            let record = &chat.record;
            if matches!(record.failure, Some(ChatFailure::Lost)) {
                return Ok(Unconfirmed);
            }
            if task.state == AgentState::Failed || record.failure.is_some() {
                return Ok(Failure);
            }
            if record.process == ChatProcess::Unknown
                || record.lost_turn
                || chats::waiting(tx, &task.id)?.1
            {
                return Ok(Unconfirmed);
            }
            if record.turn.is_some()
                || record.awaiting_turn.is_some()
                || record.compacting.is_some()
                || task.state == AgentState::Preparing
                || !chats::open_requests(tx, &task.id)?.is_empty()
            {
                return Ok(if usable(task, chat) {
                    Running
                } else {
                    Unconfirmed
                });
            }
            latest(tx, &task.id)?
        }
        Which::Request(id) | Which::FollowUp(id) => Some(id),
        Which::First => tx.query_row(
            "SELECT request_id FROM agents_tasks WHERE id=?1",
            [&task.id],
            |row| row.get(0),
        )?,
    };
    let Some(id) = id else {
        return Ok(Unconfirmed);
    };
    let Some((owner, row)) = chats::instruction(tx, &id)? else {
        return Ok(Unconfirmed);
    };
    if owner != task.id {
        return Ok(Unconfirmed);
    }
    receipt(tx, task, chat, row, source)
}

/// The daemon and the actor must compare the exact same request identity.
/// A completed result is meaningful only for this selected instruction.
pub(super) fn wait(
    tx: &Transaction<'_>,
    task: &AgentTask,
    chat: &ChatRow,
) -> rusqlite::Result<Option<(String, WorkStatus)>> {
    select(tx, task, chat, false)
}

fn select(
    tx: &Transaction<'_>,
    task: &AgentTask,
    chat: &ChatRow,
    prerequisite: bool,
) -> rusqlite::Result<Option<(String, WorkStatus)>> {
    let Some(request) = latest(tx, &task.id)? else {
        return Ok(None);
    };
    let Some((owner, row)) = chats::instruction(tx, &request)? else {
        return Ok(None);
    };
    if owner != task.id || row.stored.as_ref().is_none_or(|s| s.by_parent) {
        return Ok(None);
    }
    // A Wait may track a reservation. Approval of a current turn cannot move
    // to that reservation later, even if it is already the latest row.
    if prerequisite
        && (task.state != AgentState::Running
            || !super::guard::online(chat, task)
            || !chat
                .record
                .turn
                .as_ref()
                .is_some_and(|t| t.by == TurnBy::User && !t.quiet && !t.id.is_empty())
            || row.version != 1
            || row.state != InstructionState::Accepted
            || row
                .stored
                .as_ref()
                .and_then(|s| s.sent_with.as_ref())
                .map(|(g, _)| *g)
                != Some(chat.generation)
            || !chats::unfinished(tx, &task.id)?.is_empty()
            || !chats::open_requests(tx, &task.id)?.is_empty())
    {
        return Ok(None);
    }
    let identity = serde_json::to_vec(&(
        &task.id,
        task.created_ms,
        chat.generation,
        &row.id,
        row.version,
        &row.hash,
    ))
    .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    let marker = format!("{:x}", Sha256::digest(identity));
    let result = receipt(tx, task, chat, row, Source::Observed)?;
    // With Accepted and no awaiting_turn, Running proves the timeline item
    // actually points to this generation's open turn and its replay row.
    if prerequisite && result != Running {
        return Ok(None);
    }
    Ok(Some((marker, result)))
}

impl AgentsService {
    pub async fn workflow_status(
        &self,
        task_id: &str,
        request_id: Option<&str>,
    ) -> Result<WorkStatus> {
        let which = request_id.map_or(Which::Latest, |id| Which::Request(id.into()));
        self.workflow_read(task_id, which).await
    }

    /// A missing workflow receipt is not a result, even if the same ID
    /// names a completed instruction sent through another path.
    pub async fn workflow_follow_up(&self, task_id: &str, request: &str) -> Result<WorkStatus> {
        crate::limits::identity(request)?;
        self.workflow_read(task_id, Which::FollowUp(request.into()))
            .await
    }

    /// Select the current instruction and read its outcome in one snapshot.
    /// Progress, acceptance, and opening or ending its turn do not change the
    /// selection. A user edit, another request, or a new generation does.
    pub async fn workflow_wait(&self, task_id: &str) -> Result<(String, WorkStatus)> {
        self.workflow_selection(task_id, false).await
    }

    /// Initial preview and approval require a running user turn. Later reads
    /// use the same marker through completion, without selecting a new turn.
    pub async fn workflow_prerequisite(&self, task_id: &str) -> Result<(String, WorkStatus)> {
        self.workflow_selection(task_id, true).await
    }

    async fn workflow_selection(
        &self,
        task_id: &str,
        prerequisite: bool,
    ) -> Result<(String, WorkStatus)> {
        crate::limits::identity(task_id)?;
        let id = task_id.to_owned();
        let selected = self
            .db
            .read(move |tx| {
                let Some(task) = store::get(tx, &id)?.filter(eligible) else {
                    return Ok(None);
                };
                let ReadChat::Found(chat) = chats::read(tx, &id)? else {
                    return Ok(None);
                };
                select(tx, &task, &chat, prerequisite)
            })
            .await
            .internal("read selected workflow instruction")?;
        selected.ok_or_else(|| AgentsError::ChatOff {}.into())
    }

    pub async fn workflow_first(&self, task_id: &str) -> Result<WorkStatus> {
        self.workflow_read(task_id, Which::First).await
    }

    async fn workflow_read(&self, task_id: &str, which: Which) -> Result<WorkStatus> {
        let id = task_id.to_owned();
        let read = self
            .db
            .read(move |tx| {
                let Some(task) = store::get(tx, &id)? else {
                    return Ok(None);
                };
                if !eligible(&task) {
                    return Ok(None);
                }
                let ReadChat::Found(chat) = chats::read(tx, &id)? else {
                    return Ok(Some(Unconfirmed));
                };
                status(tx, &task, &chat, which).map(Some)
            })
            .await
            .internal("read workflow instruction status")?;
        read.ok_or_else(|| AgentsError::ChatOff {}.into())
    }
}
