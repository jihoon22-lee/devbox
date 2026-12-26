//! A child records the outcome in its own write. Only the app or a confirmed
//! delivery can consume it. Neither operation sends anything to the parent actor.
use crate::{
    AgentTask, AgentsError, AgentsService,
    chat::{ChatWrite, store::ChatRow},
    service::Result,
    state::AgentState,
};
use devbox_harness::adapter::TurnEnd;
use devbox_protocol::{Done, Internal};
use rusqlite::{Transaction, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChildNews {
    pub id: i64,
    pub number: u32,
    pub what: NewsKind,
    pub at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum NewsKind {
    Finished,
    Failed,
    Stopped,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TakeNews {
    pub id: String,
    pub news: Vec<i64>,
}

fn record(
    tx: &Transaction<'_>,
    task: &AgentTask,
    what: &str,
    mark: String,
    at_ms: i64,
) -> rusqlite::Result<bool> {
    let Some(parent) = &task.delegated_by else {
        return Ok(false);
    };
    Ok(tx.execute(
        "INSERT INTO agents_news(parent,number,what,mark,at_ms)
         SELECT parent,number,?3,?4,?5 FROM agents_children
         WHERE parent=?1 AND task=?2 AND state='bound'
         ON CONFLICT(parent,number,what,mark) DO NOTHING",
        params![parent, task.id, what, mark, at_ms],
    )? == 1)
}

pub(crate) fn ended(
    tx: &Transaction<'_>,
    task: &AgentTask,
    chat: &mut ChatRow,
    turn: &str,
    end: &TurnEnd,
    at_ms: i64,
) -> rusqlite::Result<()> {
    let what = match end {
        TurnEnd::Completed | TurnEnd::Quiet => "finished",
        TurnEnd::Interrupted => "stopped",
        TurnEnd::Failed { .. } => "failed",
    };
    let mark = format!("{}:{turn}", chat.generation);
    chat.record.new_child_news |= record(tx, task, what, mark, at_ms)?;
    Ok(())
}

pub(crate) fn failure(
    tx: &Transaction<'_>,
    task: &AgentTask,
    generation: u32,
    at_ms: i64,
) -> rusqlite::Result<bool> {
    if task.state != AgentState::Failed || task.delegated_by.is_none() {
        return Ok(false);
    }
    record(tx, task, "failed", format!("{generation}:end"), at_ms)
}

pub(super) fn visible(tx: &Transaction<'_>, parent: &str) -> rusqlite::Result<Vec<ChildNews>> {
    tx.prepare(
        "SELECT id,number,what,at_ms FROM agents_news WHERE parent=?1 AND taken=0 ORDER BY id",
    )?
    .query_map([parent], |row| {
        let what = match row.get::<_, String>(2)?.as_str() {
            "finished" => NewsKind::Finished,
            "failed" => NewsKind::Failed,
            "stopped" => NewsKind::Stopped,
            _ => return Err(rusqlite::Error::InvalidQuery),
        };
        Ok(ChildNews {
            id: row.get(0)?,
            number: row.get(1)?,
            what,
            at_ms: row.get(3)?,
        })
    })?
    .collect()
}

/// The receipt hook only knows the call key. Detect a change even when no
/// other property of the parent's chat changed in that write.
/// Changes to unread news and to held seats both affect the parent's screen.
pub(crate) fn pending(tx: &Transaction<'_>, parent: &str) -> rusqlite::Result<(u64, u64)> {
    tx.prepare_cached(
        "SELECT (SELECT count(*) FROM agents_news WHERE parent=?1 AND taken=0),
        (SELECT count(*) FROM agents_children WHERE parent=?1 AND state='held')",
    )?
    .query_row([parent], |r| Ok((r.get(0)?, r.get(1)?)))
}

pub(super) fn take(tx: &Transaction<'_>, parent: &str, id: i64) -> rusqlite::Result<()> {
    tx.prepare_cached("UPDATE agents_news SET taken=1 WHERE parent=?1 AND id=?2 AND taken=0")?
        .execute(params![parent, id])?;
    Ok(())
}

impl AgentsService {
    pub async fn news_taken(&self, p: TakeNews) -> Result<Done> {
        let task = self.get(&p.id).await?;
        let generation = task.chat.ok_or(AgentsError::NotChat {})?.generation;
        let result = self
            .chat_write(&p.id, generation, move |tx, chat, _| {
                for id in p.news {
                    take(tx, &chat.id, id).internal("take child news")?;
                }
                Ok(())
            })
            .await?;
        match result {
            ChatWrite::Done(()) => Ok(Done {
                rev: self.db.rev().to_string(),
            }),
            ChatWrite::Unreadable => Err(AgentsError::ChatUnreadable {}.into()),
            ChatWrite::Over => Err(AgentsError::ChatChanged {
                generation: self
                    .get(&p.id)
                    .await?
                    .chat
                    .map_or(0, |chat| chat.generation),
            }
            .into()),
            ChatWrite::Panicked => Err(devbox_protocol::Fail::Internal("take child news".into())),
        }
    }
}

pub(crate) fn busy_child(tx: &Transaction<'_>, parent: &str) -> rusqlite::Result<bool> {
    let mut seats = tx.prepare_cached(
        "SELECT task FROM agents_children WHERE parent=?1 AND state='bound' AND task IS NOT NULL",
    )?;
    for child in seats.query_map([parent], |r| r.get::<_, String>(0))? {
        if super::seats::busy(tx, &child?)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn keeps_result(tx: &Transaction<'_>, child: &str) -> rusqlite::Result<bool> {
    tx.prepare_cached(
        "SELECT 1 FROM agents_children c JOIN agents_tasks t ON t.id=c.parent
        JOIN agents_news n ON n.parent=c.parent AND n.number=c.number
        WHERE c.task=?1 AND c.state='bound' AND t.state<>'closed'
          AND n.taken=0 AND n.what IN ('finished','failed','stopped')",
    )?
    .exists([child])
}
