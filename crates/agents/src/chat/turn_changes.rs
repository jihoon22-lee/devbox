//! A turn is what one conversation's tool reported. Never consult the working folder.

use crate::{
    limits::PAGE_BYTES,
    model::AgentsError,
    service::{AgentsService, Result},
};
use devbox_harness::model::{ChatFileChange, ItemStatus};
use devbox_protocol::{Fail, Internal};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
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

// Only materialize a difference after the paths and counts have their space.
// The stored JSON is produced by the same serializer as the wire reply.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Report<'a> {
    #[serde(default)]
    at_ms: i64,
    #[serde(borrow)]
    item: Body<'a>,
}

#[derive(Deserialize)]
struct Body<'a> {
    kind: &'a str,
    #[serde(default)]
    status: ItemStatus,
    #[serde(default, borrow)]
    files: Vec<File<'a>>,
    #[serde(default)]
    more: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct File<'a> {
    path: String,
    #[serde(default)]
    change: ChatFileChange,
    #[serde(default, borrow)]
    diff: Option<&'a RawValue>,
    #[serde(default)]
    left_out: u64,
}

/// Keep a page at most, in global order even when paths repeat.
#[derive(Default)]
struct Differences {
    bytes: usize,
    held: Vec<(usize, usize, Box<RawValue>)>,
}

impl Differences {
    fn add(&mut self, file: usize, step: usize, diff: &RawValue) {
        if self.bytes > PAGE_BYTES || diff.get() == "\"\"" {
            return;
        }
        // Two quotes are already included for every empty difference.
        self.bytes += diff.get().len().saturating_sub(2);
        if self.bytes <= PAGE_BYTES {
            self.held.push((file, step, diff.to_owned()));
        }
    }

    fn fill(self, page: &mut TurnChanges) -> rusqlite::Result<()> {
        let mut bytes = serde_json::to_vec(page)
            .map_err(|_| rusqlite::Error::InvalidQuery)?
            .len();
        page.cut |= bytes + self.bytes > PAGE_BYTES;
        for (file, step, diff) in self.held {
            bytes += diff.get().len().saturating_sub(2);
            if bytes > PAGE_BYTES {
                break;
            }
            page.files[file].steps[step].diff =
                serde_json::from_str(diff.get()).map_err(|_| rusqlite::Error::InvalidQuery)?;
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
    // Reserve the largest possible turn IDs and fixed numeric fields. Count actual
    // escaped metadata before retaining it, even when thousands of steps share a path.
    let mut budget = PAGE_BYTES - 3 * 6 * 1024 - 256;
    let mut statement = tx.prepare_cached(REPORTS)?;
    let mut rows = statement.query([id, turn])?;
    while let Some(row) = rows.next()? {
        let position: i64 = row.get(0)?;
        first.get_or_insert(position);
        let text = row
            .get_ref(2)?
            .as_str()
            .map_err(|_| rusqlite::Error::InvalidQuery)?;
        let Report { at_ms, item } =
            serde_json::from_str(text).map_err(|_| rusqlite::Error::InvalidQuery)?;
        page.started_ms.get_or_insert(at_ms);
        if row.get::<_, bool>(1)? || item.status != ItemStatus::Done {
            continue;
        }
        if item.kind == "command" {
            page.commands += 1;
            continue;
        }
        if item.kind != "files" {
            return Err(rusqlite::Error::InvalidQuery);
        }
        page.more = page.more.saturating_add(item.more);
        for File {
            path,
            change,
            diff,
            left_out,
        } in item.files
        {
            let step = TurnStep {
                position: position as u64,
                at_ms,
                change,
                diff: String::new(),
                left_out,
            };
            let mut cost = serde_json::to_vec(&step)
                .map_err(|_| rusqlite::Error::InvalidQuery)?
                .len()
                + 1;
            if !by_path.contains_key(&path) {
                cost += serde_json::to_vec(&path)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?
                    .len()
                    + 24;
            }
            if cost > budget {
                page.more = page.more.saturating_add(1);
                page.cut = true;
                budget = 0;
                continue;
            }
            budget -= cost;
            let at = *by_path.entry(path.clone()).or_insert_with(|| {
                let at = page.files.len();
                page.files.push(TurnFile {
                    path,
                    steps: Vec::new(),
                });
                at
            });
            let steps = &mut page.files[at].steps;
            if let Some(diff) = diff {
                differences.add(at, steps.len(), diff);
            }
            steps.push(step);
        }
    }
    Ok(first)
}

const ACTIVE: &str = "SELECT json_extract(body,'$.turn.id') FROM agents_chats WHERE id=?1";
const EXISTS: &str = "SELECT EXISTS(SELECT 1 FROM agents_tasks WHERE id=?1)";
const LAST: &str = "SELECT turn FROM agents_items INDEXED BY agents_items_latest
    WHERE chat=?1 AND turn IS NOT NULL ORDER BY position DESC LIMIT 1";
const FIRST: &str = "SELECT position FROM agents_items INDEXED BY agents_items_any_turn
    WHERE chat=?1 AND turn=?2 ORDER BY position LIMIT 1";
const USER: &str =
    "SELECT json_extract(body,'$.atMs') FROM agents_items INDEXED BY agents_items_any_turn
    WHERE chat=?1 AND turn=?2 AND kind='user' ORDER BY position LIMIT 1";
pub(super) const REPORTS: &str =
    "SELECT position,open,body FROM agents_items INDEXED BY agents_items_turn
    WHERE chat=?1 AND turn=?2 AND kind IN ('files','command') ORDER BY position";

// Visit a turn only at its first report, even when different turns' reports interleave.
const PREVIOUS: &str = "SELECT r.turn FROM agents_items r INDEXED BY agents_items_report_position
    WHERE r.chat=?1 AND r.kind IN ('files','command') AND r.turn IS NOT NULL AND r.position<?2
    AND NOT EXISTS (SELECT 1 FROM agents_items e INDEXED BY agents_items_turn
        WHERE e.chat=?1 AND e.turn=r.turn AND e.kind IN ('files','command') AND e.position<r.position)
    ORDER BY r.position DESC LIMIT 1";
const NEXT: &str = "SELECT r.turn FROM agents_items r INDEXED BY agents_items_report_position
    WHERE r.chat=?1 AND r.kind IN ('files','command') AND r.turn IS NOT NULL AND r.position>?2
    AND NOT EXISTS (SELECT 1 FROM agents_items e INDEXED BY agents_items_turn
        WHERE e.chat=?1 AND e.turn=r.turn AND e.kind IN ('files','command') AND e.position<r.position)
    ORDER BY r.position LIMIT 1";

#[cfg(test)]
pub(super) fn steps(tx: &Transaction<'_>) -> rusqlite::Result<i32> {
    use rusqlite::StatementStatus;
    let mut steps = 0;
    for sql in [ACTIVE, EXISTS, LAST, FIRST, USER, REPORTS, PREVIOUS, NEXT] {
        steps += tx
            .prepare_cached(sql)?
            .reset_status(StatementStatus::VmStep);
    }
    Ok(steps)
}

pub(super) fn read(
    tx: &Transaction<'_>,
    request: GetTurnChanges,
) -> rusqlite::Result<std::result::Result<TurnChanges, AgentsError>> {
    let id = request.id.as_str();
    let active: Option<Option<String>> = tx
        .prepare_cached(ACTIVE)?
        .query_row([id], |row| row.get(0))
        .optional()?;
    let Some(active) = active else {
        let exists: bool = tx
            .prepare_cached(EXISTS)?
            .query_row([id], |row| row.get(0))?;
        return Ok(Err(if exists {
            AgentsError::NotChat {}
        } else {
            AgentsError::NotFound { id: request.id }
        }));
    };
    // A running turn may have only an open answer, which is not indexed yet.
    let last: Option<String> = if request.turn.is_none() && active.is_none() {
        tx.prepare_cached(LAST)?
            .query_row([id], |row| row.get(0))
            .optional()?
    } else {
        None
    };
    let Some(turn) = request
        .turn
        .as_deref()
        .or(active.as_deref())
        .or(last.as_deref())
    else {
        return Ok(Ok(TurnChanges::default()));
    };
    let first: Option<i64> = tx
        .prepare_cached(FIRST)?
        .query_row([id, turn], |row| row.get(0))
        .optional()?;
    let running = active.as_deref() == Some(turn);
    let first = match first {
        Some(position) => position,
        // With no indexed item yet, all earlier reports precede the active turn.
        None if running => i64::MAX,
        None => return Ok(Err(AgentsError::InvalidInput)),
    };
    let mut page = TurnChanges {
        turn: Some(turn.into()),
        running,
        started_ms: tx
            .prepare_cached(USER)?
            .query_row([id, turn], |row| row.get(0))
            .optional()?,
        ..Default::default()
    };
    let mut differences = Differences::default();
    let at = report(tx, id, turn, &mut page, &mut differences)?.unwrap_or(first);
    let neighbour = |sql| {
        tx.prepare_cached(sql)?
            .query_row(params![id, at], |row| row.get(0))
            .optional()
    };
    page.previous = neighbour(PREVIOUS)?;
    page.next = neighbour(NEXT)?;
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
