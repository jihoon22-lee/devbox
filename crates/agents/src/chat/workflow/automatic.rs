//! Automatic follow-ups need affirmative evidence for the exact preceding
//! instruction. All checks here are reads, except for observations committed
//! alongside the host's ordered events. They never run a tool or take news.
use super::{WorkStatus, eligible, guard, status};
use crate::{
    AgentMode, AgentTask, AgentsError, AgentsService,
    chat::{
        model::InstructionState,
        store::{self as chats, ChatRow, ReadChat},
    },
    service::{Result, now_ms},
    store,
};
use devbox_harness::adapter::{QuotaSignal, TurnBy};
use devbox_protocol::Internal;
use devbox_workflows::DeliveryCondition;
use rusqlite::{OptionalExtension, Transaction, params};
use sha2::{Digest, Sha256};

pub(in crate::chat) fn clear(tx: &Transaction<'_>, chat: &ChatRow) -> rusqlite::Result<()> {
    if chat.record.tool == "codex" {
        tx.prepare_cached(
            "UPDATE agents_replay_turns SET quota_reached=0,reset_ms=NULL
             WHERE chat=?1 AND generation=?2 AND (quota_reached=1 OR reset_ms IS NOT NULL)",
        )?
        .execute(params![chat.id, chat.generation])?;
    }
    Ok(())
}

pub(in crate::chat) fn observe(
    tx: &Transaction<'_>,
    chat: &ChatRow,
    signal: QuotaSignal,
    at_ms: i64,
) -> rusqlite::Result<()> {
    if chat.record.tool != "codex" {
        return Ok(());
    }
    let own = |turn: &str| {
        chat.record
            .turn
            .as_ref()
            .is_some_and(|open| !open.quiet && open.by == TurnBy::User && open.id == turn)
    };
    match signal {
        QuotaSignal::Reached { turn } if own(&turn) => {
            // The adapter places this before a failed TurnEnded in the
            // same batch. The terminal outcome must still be UsageLimit.
            tx.prepare_cached(
                "UPDATE agents_replay_turns SET quota_reached=1 WHERE chat=?1
                 AND generation=?2 AND turn=?3 AND outcome IS NULL",
            )?
            .execute(params![chat.id, chat.generation, turn])?;
        }
        QuotaSignal::Window {
            turn,
            earliest_ms,
            reset_ms,
        } if at_ms > 0
            && earliest_ms > at_ms
            && reset_ms >= earliest_ms
            && (own(&turn) || chat.record.turn.is_none()) =>
        {
            // An account frame has no thread of its own. The live adapter
            // binds it to its one open turn or the immediately preceding
            // ended turn. An idle update cannot authorize an earlier task.
            let current = own(&turn);
            let updated = tx
                .prepare_cached(
                    "UPDATE agents_replay_turns SET reset_ms=?4 WHERE chat=?1
                 AND generation=?2 AND turn=?3
                 AND ((?5 AND outcome IS NULL) OR
                   (NOT ?5 AND outcome='failed' AND quota_reached=1 AND ended_ms<=?6))",
                )?
                .execute(params![
                    chat.id,
                    chat.generation,
                    turn,
                    reset_ms,
                    current,
                    at_ms
                ])?;
            if updated == 0 {
                clear(tx, chat)?;
            }
        }
        _ => clear(tx, chat)?,
    }
    Ok(())
}

struct Latest {
    instruction: String,
    success: bool,
    reset_ms: Option<i64>,
}

impl Latest {
    fn allowed(&self, expected_reset: Option<i64>) -> bool {
        match expected_reset {
            Some(at) => !self.success && self.reset_ms == Some(at),
            None => self.success,
        }
    }
}

/// Only a real, unedited instruction of this live generation can qualify.
/// In particular, TurnEnd::Quiet and a forced process cleanup are not proof.
fn selected(
    tx: &Transaction<'_>,
    chat: &ChatRow,
    task: &AgentTask,
) -> rusqlite::Result<Option<Latest>> {
    if !guard::available(tx, chat, task)? {
        return Ok(None);
    }
    let Some(id) = status::latest(tx, &task.id)? else {
        return Ok(None);
    };
    let Some((owner, row)) = chats::instruction(tx, &id)? else {
        return Ok(None);
    };
    if owner != task.id
        || row.version != 1
        || row.state != InstructionState::Accepted
        || !row.stored.as_ref().is_some_and(|stored| {
            !stored.by_parent
                && stored
                    .sent_with
                    .as_ref()
                    .is_some_and(|(generation, _)| *generation == chat.generation)
        })
    {
        return Ok(None);
    }
    // available() has checked the timeline key, its actual owner and outcome.
    let Some((success, reset_ms)) = tx
        .prepare_cached(
            "SELECT r.outcome='completed',
                 CASE WHEN r.outcome='failed' AND r.quota_reached=1
                         AND r.reset_ms>r.ended_ms THEN r.reset_ms END
         FROM agents_items i JOIN agents_replay_turns r
           ON r.chat=i.chat AND r.turn=i.turn AND r.generation=?2
         WHERE i.chat=?1 AND i.key=?3 AND i.kind='user' AND i.open=0
          AND r.opened_change<i.change AND r.outcome IN ('completed','failed')
          AND NOT EXISTS (SELECT 1 FROM agents_replay_turns newer
            WHERE newer.chat=r.chat AND newer.generation=r.generation
              AND newer.opened_change>r.opened_change AND newer.outcome IS NOT NULL)",
        )?
        .query_row(params![chat.id, chat.generation, format!("i:{id}")], |r| {
            Ok((r.get::<_, bool>(0)?, r.get::<_, Option<i64>>(1)?))
        })
        .optional()?
    else {
        return Ok(None);
    };
    Ok(Some(Latest {
        instruction: id,
        success,
        reset_ms: reset_ms.filter(|_| chat.record.tool == "codex"),
    }))
}

/// The actor checks again inside the transaction that consumes the reservation.
/// The daemon may review a future boundary; actual dispatch cannot precede it.
pub(in crate::chat) fn admit(
    tx: &Transaction<'_>,
    chat: &ChatRow,
    task: &AgentTask,
    condition: DeliveryCondition,
) -> rusqlite::Result<bool> {
    let expected_reset = condition.reset_ms;
    if expected_reset.is_some_and(|at| now_ms() < at) {
        return Ok(false);
    }
    if let Some(grant) = condition.delegation {
        let Some((id, at_ms)) =
            latest_news(tx, &task.id, &grant.child)?.and_then(|bound| bound.result)
        else {
            return Ok(false);
        };
        if id <= grant.point
            || at_ms < grant.accepted_ms
            || grant.cause != news_cause(&task.id, &grant.child, id)
        {
            return Ok(false);
        }
    }
    if let Some((source, expected)) = condition.prerequisite {
        let Some(owner) = store::get(tx, &source)?.filter(eligible) else {
            return Ok(false);
        };
        let ReadChat::Found(prior) = chats::read(tx, &source)? else {
            return Ok(false);
        };
        // A previously ready source may have been paused or replaced
        // while the actor was rechecking the target outside this write.
        if !matches!(status::wait(tx,&owner,&prior)?,Some((marker,WorkStatus::Success)) if marker==expected)
            || !selected(tx, &prior, &owner)?.is_some_and(|last| last.success)
        {
            return Ok(false);
        }
    }
    Ok(selected(tx, chat, task)?.is_some_and(|last| last.allowed(expected_reset)))
}

impl AgentsService {
    async fn workflow_latest(&self, task_id: &str) -> Result<Option<Latest>> {
        crate::limits::identity(task_id)?;
        let id = task_id.to_owned();
        self.db
            .read(move |tx| {
                let Some(task) = store::get(tx, &id)?.filter(eligible) else {
                    return Ok(None);
                };
                let ReadChat::Found(chat) = chats::read(tx, &id)? else {
                    return Ok(None);
                };
                selected(tx, &chat, &task)
            })
            .await
            .internal("read workflow predecessor")
    }

    pub async fn workflow_latest_is(&self, task_id: &str, request_id: &str) -> Result<bool> {
        crate::limits::identity(request_id)?;
        Ok(self
            .workflow_latest(task_id)
            .await?
            .is_some_and(|last| last.instruction == request_id))
    }

    pub async fn workflow_reset(&self, task_id: &str) -> Result<Option<i64>> {
        Ok(self
            .workflow_latest(task_id)
            .await?
            .and_then(|last| last.reset_ms))
    }

    pub async fn workflow_automatic(
        &self,
        task_id: &str,
        expected_reset: Option<i64>,
    ) -> Result<()> {
        if self.stop.is_cancelled()
            || !self
                .workflow_latest(task_id)
                .await?
                .is_some_and(|last| last.allowed(expected_reset))
        {
            return Err(AgentsError::ChatOff {}.into());
        }
        Ok(())
    }

    /// The row id is the receipt, including a new revision of an old answer.
    /// Reading or dismissing it in the inbox never changes its identity.
    pub async fn workflow_news(&self, parent: &str, child: &str) -> Result<Option<(i64, i64)>> {
        crate::limits::identity(parent)?;
        crate::limits::identity(child)?;
        let (parent, child) = (parent.to_owned(), child.to_owned());
        let read = self
            .db
            .read(move |tx| latest_news(tx, &parent, &child))
            .await
            .internal("read direct child receipt")?;
        read.map(|bound| bound.result)
            .ok_or_else(|| AgentsError::ChatOff {}.into())
    }
}

/// A child result can cause a send only once, independent of the grant,
/// prompt or deadline. The ordered fields include both sides of the seat.
pub fn news_cause(parent: &str, child: &str, id: i64) -> String {
    let tuple = serde_json::json!(["devbox-child-news-v1", parent, child, id]);
    format!("auto-{:x}", Sha256::digest(tuple.to_string().as_bytes()))
}

// Distinguish a valid child with no eligible news from an invalid seat.
struct BoundChild {
    result: Option<(i64, i64)>,
}

fn latest_news(
    tx: &Transaction<'_>,
    parent: &str,
    child: &str,
) -> rusqlite::Result<Option<BoundChild>> {
    let Some(owner) = store::get(tx, parent)?.filter(eligible) else {
        return Ok(None);
    };
    let Some(task) = store::get(tx, child)? else {
        return Ok(None);
    };
    if task.mode!=AgentMode::Chat || task.imported || task.was_chat
        || task.delegated_by.as_ref()!=Some(&owner.id)
        || !tx.prepare_cached(
            "SELECT 1 FROM agents_children c JOIN agents_delegation d ON d.parent=c.parent AND d.line=c.line
             WHERE c.parent=?1 AND c.task=?2 AND c.state='bound'
               AND NOT EXISTS (SELECT 1 FROM agents_children WHERE task=?1)"
        )?.exists(params![parent,child])?
    {
        return Ok(None);
    }
    // Validate the newest receipt itself. A missing answer or interrupted
    // replacement cannot resurrect an older success for the same seat.
    let result=tx.prepare_cached(
        "SELECT n.id,n.at_ms FROM agents_news n
         JOIN agents_children c ON c.parent=n.parent AND c.task=n.task AND c.number=n.number
         JOIN agents_chats a ON a.id=n.task AND a.generation=n.generation
         JOIN agents_replay_turns r ON r.chat=a.id AND r.generation=a.generation AND r.turn=n.turn
         WHERE n.id=(SELECT id FROM agents_news WHERE parent=?1 AND task=?2 ORDER BY id DESC LIMIT 1)
           AND n.at_ms>0
           AND ((n.what='finished' AND r.outcome='completed') OR (n.what='failed' AND r.outcome='failed'))
           AND NOT EXISTS (SELECT 1 FROM agents_replay_turns newer
             WHERE newer.chat=r.chat AND newer.generation=r.generation
               AND newer.opened_change>r.opened_change AND newer.outcome IS NOT NULL)
           AND (n.answer IS NULL OR EXISTS (SELECT 1 FROM agents_items i
              WHERE i.chat=n.task AND i.key=n.answer AND i.kind='answer' AND i.turn=n.turn
                AND i.open=0 AND json_extract(i.body,'$.generation')=n.generation))"
    )?.query_row(params![parent,child],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?))).optional()?;
    Ok(Some(BoundChild { result }))
}
