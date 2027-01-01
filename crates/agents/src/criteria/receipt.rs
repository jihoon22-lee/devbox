//! The inbox can retain an older unread answer after its source has started another turn.
use super::{AgentState, CriterionStatus, store};
use crate::{AgentMode, AgentTask};
use rusqlite::{OptionalExtension, Transaction, params};

#[derive(Default)]
pub(super) struct Receipt {
    pub status: CriterionStatus,
    pub mark: Option<String>,
    pub at: Option<i64>,
}

fn without_mark(status: CriterionStatus) -> Receipt {
    Receipt {
        status,
        ..Default::default()
    }
}

fn matches(tx: &Transaction<'_>, task: &AgentTask, mark: &str, at: i64) -> rusqlite::Result<bool> {
    if task.mode == AgentMode::Cli {
        return Ok(mark == format!("cli:{}:{at}", task.activity_seq));
    }
    if let Some(news) = mark
        .strip_prefix("news:")
        .and_then(|id| id.parse::<i64>().ok())
    {
        return tx.prepare_cached(
            "SELECT 1 FROM agents_news n JOIN agents_chats c ON c.id=n.task AND c.generation=n.generation
             WHERE n.id=?1 AND n.task=?2 AND n.what='finished' AND n.at_ms=?3 AND n.answer IS NOT NULL
               AND CASE WHEN json_valid(c.body) THEN
                 json_extract(c.body,'$.lastChildTurn[0]')=n.generation AND
                 json_extract(c.body,'$.lastChildTurn[1]')=n.turn ELSE 0 END"
        )?.exists(params![news,task.id,at]);
    }
    tx.prepare_cached(
        "SELECT 1 FROM agents_chats WHERE id=?1 AND ?2='answer:'||generation||':'||change",
    )?
    .exists(params![task.id, mark])
}

pub(super) fn current(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Receipt> {
    // A bad value belongs to this optional evidence source. SQL and I/O errors still fail
    // the transaction, including a read of a missing table or a damaged database file.
    match read(tx, id) {
        Err(
            rusqlite::Error::InvalidQuery
            | rusqlite::Error::FromSqlConversionFailure(..)
            | rusqlite::Error::InvalidColumnType(..)
            | rusqlite::Error::IntegralValueOutOfRange(..),
        ) => Ok(Receipt::default()),
        other => other,
    }
}

fn read(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Receipt> {
    use CriterionStatus::*;
    let Some(task) = store::get(tx, id)? else {
        return Ok(Receipt::default());
    };
    let note = task.attention.as_ref();
    if task.state == AgentState::Failed || note.is_some_and(|n| n.kind == "failed") {
        return Ok(without_mark(Failed));
    }
    if task.chat.is_some_and(|chat| chat.unknown) {
        return Ok(Receipt::default());
    }
    if matches!(
        task.state,
        AgentState::Running | AgentState::Preparing | AgentState::Waiting
    ) || task.chat.is_some_and(|chat| chat.waiting > 0)
    {
        return Ok(without_mark(Pending));
    }
    let found = tx
        .prepare_cached(
            "SELECT result_mark,result_ms,outcome FROM agents_attention WHERE task=?1
         AND result_mark IS NOT NULL AND result_ms IS NOT NULL AND outcome IS NOT NULL",
        )?
        .query_row([id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .optional()?;
    let Some((mark, at, outcome)) = found else {
        return Ok(without_mark(Pending));
    };
    if outcome == "pending" {
        return Ok(without_mark(Pending));
    }
    if outcome == "failed" {
        return Ok(without_mark(Failed));
    }
    if outcome != "result"
        // A recovered child answer may acquire a new news receipt after the original idle alert.
        || !mark.starts_with("news:") && task.state != AgentState::Closed
            && note.is_none_or(|n| {
                n.kind != "idle" || n.at_ms != at || n.seq != Some(task.activity_seq)
            })
        || !matches(tx, &task, &mark, at)?
    {
        return Ok(Receipt::default());
    }
    Ok(Receipt {
        status: Passed,
        mark: Some(mark),
        at: Some(at),
    })
}
