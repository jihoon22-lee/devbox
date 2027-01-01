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
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChildNews {
    pub id: i64,
    pub number: u32,
    pub task: String,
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

/// A task can leave its seat to a continuation that reuses its generation
/// and turn numbers. The item key is meaningful only in the original task.
struct Outcome<'a> {
    task: &'a str,
    generation: u32,
    turn: Option<&'a str>,
    answer: Option<&'a str>,
}

impl Outcome<'_> {
    fn record(
        &self,
        tx: &Transaction<'_>,
        parent: &str,
        what: &str,
        mark: &str,
        at_ms: i64,
    ) -> rusqlite::Result<bool> {
        let inserted = tx.execute(
            "INSERT INTO agents_news(parent,number,task,generation,turn,answer,what,mark,at_ms)
             SELECT parent,number,task,?3,?4,?5,?6,?7,?8 FROM agents_children
             WHERE parent=?1 AND task=?2 AND state='bound'
             ON CONFLICT(parent,number,task,what,mark) DO NOTHING",
            params![
                parent,
                self.task,
                self.generation,
                self.turn,
                self.answer,
                what,
                format!("{}:{mark}", self.generation),
                at_ms
            ],
        )? == 1;
        if inserted && matches!(what, "finished" | "failed") {
            let receipt = format!("news:{}", tx.last_insert_rowid());
            let outcome = if what == "failed" {
                "failed"
            } else {
                "pending"
            };
            crate::inbox::remember_result(tx, self.task, &receipt, at_ms, outcome)?;
        }
        Ok(inserted)
    }
}

fn remember(
    tx: &Transaction<'_>,
    parent: &str,
    chat: &mut ChatRow,
    turn: &str,
    what: &str,
    mark: &str,
    at_ms: i64,
) -> rusqlite::Result<()> {
    let outcome = Outcome {
        task: &chat.id,
        generation: chat.generation,
        turn: Some(turn),
        answer: chat.record.child_answer.as_deref(),
    };
    chat.record.new_child_news |= outcome.record(tx, parent, what, mark, at_ms)?;
    if chat.record.child_instruction.is_none() && chat.record.child_not_sent.is_none() {
        chat.record.last_child_turn = Some((chat.generation, turn.into()));
    }
    chat.record.child_answer = None;
    Ok(())
}

/// Replacing a streamed item keeps its timeline position. Only a later
/// position can supersede the selected answer. A new key goes at the end.
pub(crate) fn later_answer(
    tx: &Transaction<'_>,
    task: &str,
    selected: &str,
    incoming: &str,
) -> rusqlite::Result<bool> {
    tx.prepare_cached(
        "SELECT 1 FROM agents_items a JOIN agents_items b ON a.chat=b.chat
        WHERE a.chat=?1 AND a.key=?2 AND b.key=?3 AND a.position>b.position",
    )?
    .exists(params![task, selected, incoming])
}

/// Recovery can supply the final item after the end, even after delivery.
/// A new AUTOINCREMENT id is the receipt for this revision. The unique
/// outcome is replaced in this write, so old app and model receipts miss it.
pub(crate) fn recovered(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    generation: u32,
    turn: &str,
    key: &str,
) -> rusqlite::Result<()> {
    let mut current = tx.prepare_cached(
        "SELECT answer FROM agents_news
        WHERE task=?1 AND generation=?2 AND turn=?3 AND answer IS NOT NULL",
    )?;
    for answer in current.query_map(params![chat.id, generation, turn], |row| {
        row.get::<_, String>(0)
    })? {
        if later_answer(tx, &chat.id, &answer?, key)? {
            return Ok(());
        }
    }
    let current_receipt = tx
        .prepare_cached(
            "SELECT id FROM agents_news n JOIN agents_attention a ON a.task=n.task
        WHERE n.task=?1 AND n.generation=?2 AND n.turn=?3 AND a.result_mark=('news:'||n.id)",
        )?
        .query_row(params![chat.id, generation, turn], |row| {
            row.get::<_, i64>(0)
        })
        .optional()?;
    let changed = tx.execute(
        "INSERT OR REPLACE INTO agents_news(parent,number,task,generation,turn,answer,what,mark,at_ms)
         SELECT parent,number,task,generation,turn,?4,what,mark,at_ms FROM agents_news
         WHERE task=?1 AND generation=?2 AND turn=?3",
        params![chat.id, generation, turn, key],
    )?;
    if changed > 0
        && let Some(previous) = current_receipt
    {
        tx.execute(
            "UPDATE agents_attention SET result_mark=('news:' || ?2),
            outcome=CASE WHEN outcome='pending' THEN 'result' ELSE outcome END
            WHERE task=?1 AND result_mark=('news:' || ?3)",
            params![chat.id, tx.last_insert_rowid(), previous],
        )?;
    }
    chat.record.new_child_news |= changed > 0;
    Ok(())
}

pub(crate) fn ended(
    tx: &Transaction<'_>,
    task: &AgentTask,
    chat: &mut ChatRow,
    turn: &str,
    end: &TurnEnd,
    at_ms: i64,
) -> rusqlite::Result<()> {
    let Some(parent) = &task.delegated_by else {
        return Ok(());
    };
    let what = match end {
        TurnEnd::Completed => "finished",
        TurnEnd::Quiet => "quiet",
        TurnEnd::Interrupted => "stopped",
        TurnEnd::Failed { .. } => "failed",
    };
    remember(tx, parent, chat, turn, what, turn, at_ms)
}

/// Before process_over clears an open turn, keep the item the user or model
/// could still read. A crash is the same failure as the generation's end.
pub(crate) fn leaving(
    tx: &Transaction<'_>,
    parent: Option<&str>,
    chat: &mut ChatRow,
    asked: bool,
    at_ms: i64,
) -> rusqlite::Result<()> {
    let Some(parent) = parent else { return Ok(()) };
    let Some(turn) = chat
        .record
        .turn
        .as_ref()
        .filter(|t| !t.quiet)
        .map(|t| t.id.clone())
    else {
        return Ok(());
    };
    if asked {
        remember(tx, parent, chat, &turn, "stopped", &turn, at_ms)
    } else {
        remember(tx, parent, chat, &turn, "failed", "end", at_ms)
    }
}

pub(crate) fn failure(
    tx: &Transaction<'_>,
    task: &AgentTask,
    generation: u32,
    at_ms: i64,
) -> rusqlite::Result<bool> {
    let Some(parent) = task
        .delegated_by
        .as_ref()
        .filter(|_| task.state == AgentState::Failed)
    else {
        return Ok(false);
    };
    Outcome {
        task: &task.id,
        generation,
        turn: None,
        answer: None,
    }
    .record(tx, parent, "failed", "end", at_ms)
}

pub(super) fn visible(tx: &Transaction<'_>, parent: &str) -> rusqlite::Result<Vec<ChildNews>> {
    tx.prepare(
        "SELECT id,number,what,at_ms,task FROM agents_news WHERE parent=?1 AND taken=0 ORDER BY id",
    )?
    .query_map([parent], |row| {
        let what = match row.get::<_, String>(2)?.as_str() {
            "finished" | "quiet" => NewsKind::Finished,
            "failed" => NewsKind::Failed,
            "stopped" => NewsKind::Stopped,
            _ => return Err(rusqlite::Error::InvalidQuery),
        };
        Ok(ChildNews {
            id: row.get(0)?,
            number: row.get(1)?,
            what,
            at_ms: row.get(3)?,
            task: row.get(4)?,
        })
    })?
    .collect()
}

pub(crate) fn pending(tx: &Transaction<'_>, parent: &str) -> rusqlite::Result<bool> {
    tx.prepare_cached("SELECT 1 FROM agents_news WHERE parent=?1 AND taken=0")?
        .exists([parent])
}

pub(super) fn take(tx: &Transaction<'_>, parent: &str, id: i64) -> rusqlite::Result<bool> {
    Ok(tx
        .prepare_cached("UPDATE agents_news SET taken=1 WHERE parent=?1 AND id=?2 AND taken=0")?
        .execute(params![parent, id])?
        == 1)
}

impl AgentsService {
    pub async fn news_taken(&self, p: TakeNews) -> Result<Done> {
        let task = self.get(&p.id).await?;
        let generation = task.chat.ok_or(AgentsError::NotChat {})?.generation;
        let result = self
            .chat_write(&p.id, generation, move |tx, chat, _| {
                for id in p.news {
                    chat.record.announce |= take(tx, &chat.id, id).internal("take child news")?;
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
        "SELECT 1 FROM agents_news n JOIN agents_tasks t ON t.id=n.parent
        WHERE n.task=?1 AND t.state<>'closed' AND n.taken=0
          AND json_extract(t.body, '$.mode') IS NOT 'cli'",
    )?
    .exists([child])
}
