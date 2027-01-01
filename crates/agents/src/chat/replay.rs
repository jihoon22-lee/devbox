//! A bounded, one-transaction read of one completed chat turn for local replay.

use super::{model::StoredItem, store::ChatRow};
use crate::AgentsService;
use devbox_harness::model::{ChatItemBody, ItemStatus, NoticeCode};
use rusqlite::{OptionalExtension, Transaction, params};

// Limits apply to the full turn, including rows we intentionally do not
// reproduce. Never turn an arbitrary suffix of a long turn into a whole one.
const MAX_ROWS: usize = 256;
const MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayFault {
    Changed,
    TooLarge,
    Unavailable,
}

/// Only the explicit text and safe tool states cross the domain boundary.
/// Never serialize a StoredItem as an external protocol event.
pub enum ReplayItem {
    User(String),
    Answer(String),
    Tool(ItemStatus),
    Command(ItemStatus),
    Files(ItemStatus),
    Plan,
}

// Keep the proof in the same transaction as the actual adapter events.
// Reusing an ID revokes its old proof before any new content is accepted.
pub(super) fn opened_turn(
    tx: &Transaction<'_>,
    chat: &ChatRow,
    turn: &str,
) -> rusqlite::Result<()> {
    if turn.is_empty() || turn.len() > 1024 {
        return Ok(());
    }
    tx.prepare_cached(
        "INSERT INTO agents_replay_turns(chat,generation,turn,opened_change,outcome)
        VALUES(?1,?2,?3,?4,?5) ON CONFLICT(chat,generation,turn) DO UPDATE SET
        opened_change=excluded.opened_change,through_change=NULL,row_count=NULL,outcome=excluded.outcome,
        quota_reached=0,reset_ms=NULL,ended_ms=NULL",
    )?
    .execute(params![chat.id, chat.generation, turn, chat.change, chat.record.lost_turn.then_some("unconfirmed")])?;
    Ok(())
}

// The generation, opening change and last covered change protect against
// replacement. The bounded count catches removals, including rows reassigned
// to another turn. An absent opener cannot be certified retrospectively.
pub(super) fn completed_turn(
    tx: &Transaction<'_>,
    chat: &ChatRow,
    turn: &str,
) -> rusqlite::Result<()> {
    tx.prepare_cached(
        "UPDATE agents_replay_turns SET through_change=?4,row_count=(
        SELECT count(*) FROM (SELECT 1 FROM agents_items INDEXED BY agents_items_any_turn
          WHERE chat=?1 AND turn=?3 LIMIT ?5))
        WHERE chat=?1 AND generation=?2 AND turn=?3
          AND through_change IS NULL AND opened_change<?4",
    )?
    .execute(params![
        chat.id,
        chat.generation,
        turn,
        chat.change,
        MAX_ROWS + 1
    ])?;
    Ok(())
}

const CURRENT: &str = "
    SELECT r.opened_change,r.through_change,r.row_count
    FROM agents_chats c JOIN agents_tasks a ON a.id=c.id
    JOIN agents_replay_turns r ON r.chat=c.id AND r.generation=c.generation
    WHERE c.id=?1 AND c.generation=?2 AND json_extract(a.body,'$.mode')='chat'
      AND r.turn=?3 AND r.through_change<=c.change AND r.row_count IS NOT NULL
      AND json_type(c.body)='object'
      AND (coalesce(json_type(c.body,'$.turn'),'null')='null'
        OR (json_type(c.body,'$.turn.id')='text' AND json_extract(c.body,'$.turn.id')<>?3))";

// The generated turn column intentionally excludes open text rows. Checking
// only agents_items_any_turn would accept a turn with an unfinished answer.
const OPEN: &str = "
    SELECT body FROM agents_items INDEXED BY agents_items_open
    WHERE chat=?1 AND open=1 LIMIT ?2";
const ROWS: &str = "
    SELECT position,kind,open,body,change FROM agents_items INDEXED BY agents_items_any_turn
    WHERE chat=?1 AND turn=?2 ORDER BY position LIMIT ?3";

#[derive(Default)]
struct Window {
    rows: Vec<ReplayItem>,
    selected: bool,
    started: bool,
    answered: bool,
}

impl Window {
    fn add(&mut self, item: ChatItemBody, target: bool) -> Result<(), ReplayFault> {
        use ReplayFault::Changed;
        let entry = match item {
            ChatItemBody::User { text, .. } => {
                self.selected |= target;
                self.started = true;
                ReplayItem::User(text)
            }
            ChatItemBody::Answer { text, .. } => {
                self.answered = !text.trim().is_empty();
                self.selected |= target && self.answered;
                ReplayItem::Answer(text)
            }
            ChatItemBody::Tool { status, .. } => {
                if status == ItemStatus::Running {
                    return Err(Changed);
                }
                self.selected |= target && status == ItemStatus::Done;
                ReplayItem::Tool(status)
            }
            ChatItemBody::Command { status, .. } => {
                if status == ItemStatus::Running {
                    return Err(Changed);
                }
                self.selected |= target && status == ItemStatus::Done;
                ReplayItem::Command(status)
            }
            ChatItemBody::Files { status, .. } => {
                if status == ItemStatus::Running {
                    return Err(Changed);
                }
                self.selected |= target && status == ItemStatus::Done;
                ReplayItem::Files(status)
            }
            ChatItemBody::Plan { .. } => ReplayItem::Plan,
            ChatItemBody::Notice { code, .. } => {
                match code {
                    NoticeCode::StartedByTool => self.started = true,
                    NoticeCode::ToolEnded
                    | NoticeCode::TurnFailed
                    | NoticeCode::TurnStopped
                    | NoticeCode::EndedQuietly
                    | NoticeCode::LineTooLong
                    | NoticeCode::OutputLost
                    | NoticeCode::ImportCut
                    | NoticeCode::ImportUnreadable
                    | NoticeCode::RequestLost => return Err(Changed),
                    _ => {}
                }
                return Ok(());
            }
            ChatItemBody::Hidden { .. } => return Err(Changed),
            ChatItemBody::Thinking { .. }
            | ChatItemBody::Request(_)
            | ChatItemBody::Preparation { .. }
            | ChatItemBody::Compaction { .. } => return Ok(()),
        };
        self.rows.push(entry);
        Ok(())
    }
}

fn decode(body: &str, budget: &mut usize) -> Result<StoredItem, ReplayFault> {
    *budget = budget
        .checked_sub(body.len())
        .ok_or(ReplayFault::TooLarge)?;
    serde_json::from_str(body).map_err(|_| ReplayFault::Changed)
}

fn read(
    tx: &Transaction<'_>,
    chat: &str,
    generation: u32,
    turn: &str,
    target: u64,
) -> rusqlite::Result<Result<Vec<ReplayItem>, ReplayFault>> {
    use ReplayFault::{Changed, TooLarge};
    let _guard = devbox_core::log::place_only();
    let Some((opened, through, expected)) = tx
        .prepare_cached(CURRENT)?
        .query_row(params![chat, generation, turn], |row| {
            Ok((
                row.get::<_, u64>(0)?,
                row.get::<_, u64>(1)?,
                row.get::<_, usize>(2)?,
            ))
        })
        .optional()?
    else {
        return Ok(Err(Changed));
    };
    if expected > MAX_ROWS {
        return Ok(Err(TooLarge));
    }
    let mut budget = MAX_BYTES;
    let mut statement = tx.prepare_cached(OPEN)?;
    let mut open = statement.query(params![chat, MAX_ROWS + 1])?;
    let mut seen = 0;
    while let Some(row) = open.next()? {
        seen += 1;
        if seen > MAX_ROWS {
            return Ok(Err(TooLarge));
        }
        let Ok(body) = row.get_ref(0)?.as_str() else {
            return Ok(Err(Changed));
        };
        match decode(body, &mut budget) {
            Ok(stored) if stored.turn.as_deref() != Some(turn) => {}
            Ok(_) => return Ok(Err(Changed)),
            Err(fault) => return Ok(Err(fault)),
        }
    }

    let mut window = Window::default();
    let mut statement = tx.prepare_cached(ROWS)?;
    let mut rows = statement.query(params![chat, turn, MAX_ROWS + 1])?;
    let mut count = 0;
    while let Some(row) = rows.next()? {
        count += 1;
        if count > MAX_ROWS {
            return Ok(Err(TooLarge));
        }
        let position: u64 = row.get(0)?;
        if row.get::<_, bool>(2)? {
            return Ok(Err(Changed));
        }
        let Ok(body) = row.get_ref(3)?.as_str() else {
            return Ok(Err(Changed));
        };
        let stored = match decode(body, &mut budget) {
            Ok(stored) => stored,
            Err(fault) => return Ok(Err(fault)),
        };
        if stored.turn.as_deref() != Some(turn) || stored.item.kind() != row.get::<_, String>(1)? {
            return Ok(Err(Changed));
        }
        let change: u64 = row.get(4)?;
        if change > through {
            return Ok(Err(Changed));
        }
        if stored.generation != generation {
            if position == target {
                return Ok(Err(Changed));
            }
            continue;
        }
        if change <= opened {
            return Ok(Err(Changed));
        }
        if let Err(fault) = window.add(stored.item, position == target) {
            return Ok(Err(fault));
        }
    }
    if count != expected || !window.selected || !window.started || !window.answered {
        return Ok(Err(Changed));
    }
    Ok(Ok(window.rows))
}

impl AgentsService {
    pub async fn replay_turn(
        &self,
        id: String,
        generation: u32,
        turn: String,
        position: u64,
    ) -> Result<Vec<ReplayItem>, ReplayFault> {
        if id.trim().is_empty()
            || id.len() > 256
            || turn.trim().is_empty()
            || turn.len() > 1024
            || position == 0
            || position > i64::MAX as u64
        {
            return Err(ReplayFault::Changed);
        }
        self.db
            .read(move |tx| read(tx, &id, generation, &turn, position))
            .await
            .map_err(|_| ReplayFault::Unavailable)?
    }
}

#[cfg(test)]
mod tests;
