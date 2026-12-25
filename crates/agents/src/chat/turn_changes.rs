//! A turn is what one conversation's tool reported. Never consult the working folder.

use super::model::StoredItem;
use crate::{
    limits::PAGE_BYTES,
    model::AgentsError,
    service::{AgentsService, Result},
};
use devbox_harness::model::{ChatFile, ChatFileChange, ChatItemBody, ItemStatus};
use devbox_protocol::{Fail, Internal};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetTurnChanges {
    pub id: String,
    #[serde(default)]
    #[ts(optional)]
    pub turn: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TurnChanges {
    pub turn: Option<String>,
    pub started_ms: Option<i64>,
    pub running: bool,
    pub previous: Option<String>,
    pub next: Option<String>,
    pub files: Vec<TurnFile>,
    pub more: u32,
    pub commands: u32,
    pub cut: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TurnFile {
    pub path: String,
    pub steps: Vec<TurnStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TurnStep {
    pub position: u64,
    pub at_ms: i64,
    pub change: ChatFileChange,
    pub diff: String,
    pub left_out: u64,
}

// The generated column and its partial index cover only these two kinds.
pub(super) const REPORTS: &str = "SELECT position,open,body FROM agents_items
     WHERE chat=?1 AND turn=?2 AND kind IN ('files','command') ORDER BY position";

fn size(value: &impl Serialize) -> rusqlite::Result<usize> {
    serde_json::to_vec(value)
        .map(|bytes| bytes.len())
        .map_err(|_| rusqlite::Error::InvalidQuery)
}

/// Reserve room for every path and step before fitting the differences in arrival order.
/// A repeated path may put a late step at the front of the grouped result.
#[derive(Default)]
struct Differences {
    bytes: usize,
    held: Vec<(usize, usize, String, usize)>,
}

impl Differences {
    fn add(&mut self, file: usize, step: usize, diff: String) -> rusqlite::Result<()> {
        if diff.is_empty() || self.bytes > PAGE_BYTES {
            return Ok(());
        }
        // The empty string already has its two quotes in the reply.
        let extra = size(&diff)? - 2;
        self.bytes += extra;
        if self.bytes <= PAGE_BYTES {
            self.held.push((file, step, diff, extra));
        }
        Ok(())
    }

    fn fill(self, page: &mut TurnChanges) -> rusqlite::Result<()> {
        let mut bytes = size(page)?;
        page.cut = bytes + self.bytes > PAGE_BYTES;
        for (file, step, diff, extra) in self.held {
            bytes += extra;
            if bytes > PAGE_BYTES {
                break;
            }
            page.files[file].steps[step].diff = diff;
        }
        Ok(())
    }
}

fn report(
    tx: &Transaction<'_>,
    id: &str,
    turn: &str,
    page: &mut TurnChanges,
    differences: &mut Differences,
) -> rusqlite::Result<Option<i64>> {
    let mut first = None;
    let mut by_path = HashMap::new();
    let mut statement = tx.prepare_cached(REPORTS)?;
    let mut rows = statement.query([id, turn])?;
    while let Some(row) = rows.next()? {
        let position: i64 = row.get(0)?;
        first.get_or_insert(position);
        let stored: StoredItem = serde_json::from_str(&row.get::<_, String>(2)?)
            .map_err(|_| rusqlite::Error::InvalidQuery)?;
        page.started_ms.get_or_insert(stored.at_ms);
        if row.get::<_, bool>(1)? {
            continue;
        }
        match stored.item {
            ChatItemBody::Command {
                status: ItemStatus::Done,
                ..
            } => page.commands += 1,
            ChatItemBody::Files {
                status: ItemStatus::Done,
                files,
                more,
            } => {
                page.more = page.more.saturating_add(more);
                for ChatFile {
                    path,
                    change,
                    diff,
                    left_out,
                } in files
                {
                    let at = *by_path.entry(path.clone()).or_insert_with(|| {
                        let at = page.files.len();
                        page.files.push(TurnFile {
                            path,
                            steps: Vec::new(),
                        });
                        at
                    });
                    let steps = &mut page.files[at].steps;
                    differences.add(at, steps.len(), diff)?;
                    steps.push(TurnStep {
                        position: position as u64,
                        at_ms: stored.at_ms,
                        change,
                        diff: String::new(),
                        left_out,
                    });
                }
            }
            _ => {}
        }
    }
    Ok(first)
}

/// Each turn is visited at its first report only, even if later reports overlap other turns.
fn neighbours(
    tx: &Transaction<'_>,
    id: &str,
    at: i64,
    page: &mut TurnChanges,
) -> rusqlite::Result<()> {
    let mut statement = tx.prepare_cached(
        "SELECT turn,min(position) FROM agents_items INDEXED BY agents_items_turn
         WHERE chat=?1 AND kind IN ('files','command') AND turn IS NOT NULL GROUP BY turn",
    )?;
    let mut rows = statement.query([id])?;
    let (mut before, mut after) = (i64::MIN, i64::MAX);
    while let Some(row) = rows.next()? {
        let first = row.get(1)?;
        if before < first && first < at {
            before = first;
            page.previous = row.get(0)?;
        } else if at < first && first < after {
            after = first;
            page.next = row.get(0)?;
        }
    }
    Ok(())
}

/// Several instructions can belong to a running turn. Walk back over its steering
/// instructions to the first one, without parsing older turns' answers.
fn instruction(
    tx: &Transaction<'_>,
    id: &str,
    turn: &str,
    bound: i64,
) -> rusqlite::Result<Option<(i64, i64)>> {
    let mut statement = tx.prepare_cached(
        "SELECT position,json_extract(body,'$.atMs'),json_extract(body,'$.turn')
         FROM agents_items WHERE chat=?1 AND position<=?2 AND kind='user'
         ORDER BY position DESC",
    )?;
    let mut rows = statement.query(params![id, bound])?;
    let mut start = None;
    while let Some(row) = rows.next()? {
        let Some(of) = row.get::<_, Option<String>>(2)? else {
            continue;
        };
        if of == turn {
            start = Some((row.get(0)?, row.get(1)?));
        } else if start.is_some() {
            break;
        }
    }
    if start.is_some() {
        return Ok(start);
    }
    // A tool can acknowledge the instruction after its first report.
    tx.query_row(
        "SELECT position,json_extract(body,'$.atMs') FROM agents_items
         WHERE chat=?1 AND position>?2 AND kind='user' AND json_extract(body,'$.turn')=?3
         ORDER BY position LIMIT 1",
        params![id, bound, turn],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

fn read(
    tx: &Transaction<'_>,
    request: GetTurnChanges,
) -> rusqlite::Result<std::result::Result<TurnChanges, AgentsError>> {
    let id = &request.id;
    let active: Option<Option<String>> = tx
        .query_row(
            "SELECT json_extract(body,'$.turn.id') FROM agents_chats WHERE id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(active) = active else {
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM agents_tasks WHERE id=?1)",
            [id],
            |row| row.get(0),
        )?;
        return Ok(Err(if exists {
            AgentsError::NotChat {}
        } else {
            AgentsError::NotFound { id: request.id }
        }));
    };
    let last: Option<(i64, String)> = tx
        .query_row(
            "SELECT position,json_extract(body,'$.turn') FROM agents_items
         WHERE chat=?1 AND json_extract(body,'$.turn') IS NOT NULL ORDER BY position DESC LIMIT 1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((end, latest)) = last else {
        return Ok(if request.turn.is_some() {
            Err(AgentsError::InvalidInput)
        } else {
            Ok(TurnChanges::default())
        });
    };
    let turn = request.turn.as_deref().unwrap_or(&latest);
    let mut page = TurnChanges {
        turn: Some(turn.into()),
        running: turn == latest && active.as_deref() == Some(turn),
        ..Default::default()
    };
    let mut differences = Differences::default();
    let first = report(tx, id, turn, &mut page, &mut differences)?;
    let user = instruction(tx, id, turn, first.unwrap_or(end))?;
    let at = if let Some((position, started)) = user {
        page.started_ms = Some(started);
        first.unwrap_or(position)
    } else if let Some(first) = first {
        first
    } else if turn == latest {
        end
    } else {
        let position = tx.query_row(
            "SELECT position FROM agents_items WHERE chat=?1 AND json_extract(body,'$.turn')=?2 ORDER BY position LIMIT 1",
            [id, turn],
            |row| row.get(0),
        ).optional()?;
        let Some(position) = position else {
            return Ok(Err(AgentsError::InvalidInput));
        };
        position
    };
    neighbours(tx, id, at, &mut page)?;
    differences.fill(&mut page)?;
    Ok(Ok(page))
}

impl AgentsService {
    pub async fn turn_changes(&self, request: GetTurnChanges) -> Result<TurnChanges> {
        self.db
            .read(move |tx| read(tx, request))
            .await
            .internal("read changes of a turn")?
            .map_err(Fail::Domain)
    }
}
