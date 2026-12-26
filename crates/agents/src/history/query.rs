//! `agents.history`: a page of past tasks, the last closed first, searched or not.

use super::doc::{self, Place};
use super::index::codes;
use super::{GetHistory, HistoryEntry, HistoryFound, HistoryIndex, HistoryPage, HistoryPlace};
use crate::{
    model::{AgentTask, AgentsError},
    service::Result,
};
use devbox_core::{Db, log::place_only};
use devbox_protocol::{Fail, Internal};
use devbox_search::text::{excerpt, fts_matches, fts_query};
use devbox_secrets::patterns::mask_known_tokens;
use rusqlite::{Transaction, params};
use std::time::Duration;

const MAX_TEXT_CHARS: usize = 200;
const DEFAULT_LIMIT: u32 = 30;
const MAX_LIMIT: u32 = 50;
/// How long a search waits for what changed right before it.
const WAIT: Duration = Duration::from_secs(1);
/// Characters of an excerpt, and those shown before the first match.
const EXCERPT: usize = 160;
const LEAD: usize = 40;

/// What a page may hold.
struct Filter {
    profile: Option<String>,
    /// 0 any place, 1 no project, 2 `project`.
    place: i64,
    project: Option<String>,
    from_ms: i64,
    to_ms: i64,
    before: (i64, String),
    limit: usize,
}

/// A task of the page, and where the words are first.
type Hit = (String, Option<Place>);

struct Hits {
    items: Vec<Hit>,
    next: Option<String>,
}

fn checked(p: &GetHistory) -> Result<Filter> {
    let limit = p.limit.unwrap_or(DEFAULT_LIMIT);
    if p.text.chars().count() > MAX_TEXT_CHARS
        || p.text.contains('\0')
        || !(1..=MAX_LIMIT).contains(&limit)
    {
        return Err(AgentsError::InvalidInput.into());
    }
    let before = match &p.cursor {
        None => (i64::MAX, String::new()),
        Some(cursor) => cursor
            .split_once('.')
            .and_then(|(closed_ms, id)| Some((closed_ms.parse().ok()?, id.to_owned())))
            .filter(|(_, id)| crate::limits::identity(id).is_ok())
            .ok_or(AgentsError::InvalidInput)?,
    };
    let (place, project) = match &p.place {
        None => (0, None),
        Some(HistoryPlace::Unlinked) => (1, None),
        Some(HistoryPlace::Project { project_id }) => (2, Some(project_id.clone())),
    };
    Ok(Filter {
        profile: p.profile.clone(),
        place,
        project,
        from_ms: p.from_ms.unwrap_or(i64::MIN),
        to_ms: p.to_ms.unwrap_or(i64::MAX),
        before,
        limit: limit as usize,
    })
}

pub(super) async fn read(
    db: &Db,
    index: Option<&HistoryIndex>,
    p: GetHistory,
) -> Result<HistoryPage> {
    let filter = checked(&p)?;
    let text = p.text.trim();
    if text.is_empty() {
        let filling = index.is_some_and(HistoryIndex::filling);
        let (items, next) = db
            .read(move |tx| {
                let hits = last_closed(tx, &filter)?;
                Ok((
                    entries(tx, hits.items, |_| (String::new(), vec![]))?,
                    hits.next,
                ))
            })
            .await
            .internal("list past tasks")?;
        return Ok(HistoryPage {
            items,
            next,
            filling,
        });
    }
    let index = index.ok_or_else(|| Fail::Internal("search past tasks: no index".into()))?;
    let Some(query) = fts_query(text) else {
        return Ok(HistoryPage {
            items: vec![],
            next: None,
            filling: index.filling(),
        });
    };
    // Their own messages can quote the words.
    let failed = || Fail::Internal("search past tasks: the words cannot be searched".into());
    let marks = devbox_search::compile(&query.highlight, true, false).map_err(|_| failed())?;
    // Read before the index: what was missing then may be missing from the result.
    let filling = !index.caught_up(WAIT).await || index.filling();
    let hits = index
        .db
        .read(move |tx| search(tx, &query.expr, &filter))
        .await
        .map_err(|error| {
            let (sqlite, extended) = codes(&error);
            tracing::warn!(sqlite, extended, "past tasks were not searched");
            failed()
        })?;
    let next = hits.next;
    let items = db
        .read(move |tx| {
            entries(tx, hits.items, |text| {
                excerpt(text, &fts_matches(&marks, text), EXCERPT, LEAD)
            })
        })
        .await
        .internal("read past tasks")?;
    Ok(HistoryPage {
        items,
        next,
        filling,
    })
}

/// The rows of a task are in the order of its texts, so the lowest is the first match.
fn search(tx: &Transaction<'_>, words: &str, filter: &Filter) -> rusqlite::Result<Hits> {
    let rows = tx
        .prepare_cached(
            "SELECT t.task, t.closed_ms, min(r.id) FROM history_fts
  JOIN history_rows r ON r.id = history_fts.rowid JOIN history_tasks t ON t.task = r.task
 WHERE history_fts MATCH ?1 AND (?2 IS NULL OR t.profile = ?2)
   AND (?3 = 0 OR (?3 = 1 AND t.project IS NULL) OR t.project = ?4)
   AND t.closed_ms >= ?5 AND t.closed_ms < ?6 AND (t.closed_ms, t.task) < (?7, ?8)
 GROUP BY t.task ORDER BY t.closed_ms DESC, t.task DESC LIMIT ?9",
        )?
        .query_map(
            params![
                words,
                filter.profile,
                filter.place,
                filter.project,
                filter.from_ms,
                filter.to_ms,
                filter.before.0,
                filter.before.1,
                filter.limit as i64 + 1
            ],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?
        .collect::<rusqlite::Result<Vec<(String, i64, i64)>>>()?;
    let mut place = tx.prepare_cached("SELECT part,position FROM history_rows WHERE id=?1")?;
    let rows = rows.into_iter().map(|(id, closed_ms, row)| {
        let place = place.query_row([row], |row| {
            Ok(Place {
                part: row.get(0)?,
                position: row.get(1)?,
            })
        })?;
        Ok((id, closed_ms, Some(place)))
    });
    Ok(cut(rows.collect::<rusqlite::Result<_>>()?, filter.limit))
}

/// The same order without the index, which may still be filling.
fn last_closed(tx: &Transaction<'_>, filter: &Filter) -> rusqlite::Result<Hits> {
    let rows = tx
        .prepare_cached(
            "SELECT t.id, ifnull(t.closed_ms,0) AS closed FROM agents_tasks t
 WHERE t.state = 'closed' AND (?2 = 0 OR (?2 = 1 AND t.project_id IS NULL) OR t.project_id = ?3)
   AND closed >= ?4 AND closed < ?5 AND (closed, t.id) < (?6, ?7)
   AND (?1 IS NULL OR CASE WHEN json_valid(t.body) THEN json_extract(t.body,'$.profile') END = ?1)
 ORDER BY closed DESC, t.id DESC LIMIT ?8",
        )?
        .query_map(
            params![
                filter.profile,
                filter.place,
                filter.project,
                filter.from_ms,
                filter.to_ms,
                filter.before.0,
                filter.before.1,
                filter.limit as i64 + 1
            ],
            |row| Ok((row.get(0)?, row.get(1)?, None)),
        )?
        .collect::<rusqlite::Result<_>>()?;
    Ok(cut(rows, filter.limit))
}

/// The page of `limit`, from one row more if there is one.
fn cut(mut rows: Vec<(String, i64, Option<Place>)>, limit: usize) -> Hits {
    let more = rows.len() > limit;
    rows.truncate(limit);
    let last = rows.last().filter(|_| more);
    Hits {
        next: last.map(|(id, closed_ms, _)| format!("{closed_ms}.{id}")),
        items: rows.into_iter().map(|(id, _, place)| (id, place)).collect(),
    }
}

/// The tasks as they are now. One that is gone meanwhile or cannot be read is left out.
fn entries(
    tx: &Transaction<'_>,
    hits: Vec<Hit>,
    show: impl Fn(&str) -> (String, Vec<(u32, u32)>),
) -> rusqlite::Result<Vec<HistoryEntry>> {
    // A panic's message could quote the conversation.
    let _place = place_only();
    let mut items = Vec::with_capacity(hits.len());
    for (id, place) in hits {
        let Some(task) = doc::task(tx, &id)? else {
            continue;
        };
        let found = match place {
            Some(place) => doc::text(tx, &task, place)?.map(|(part, text)| {
                let (text, ranges) = show(&text);
                HistoryFound {
                    part,
                    text,
                    ranges,
                    position: place.row(),
                }
            }),
            None => None,
        };
        items.push(entry(task, found));
    }
    Ok(items)
}

fn entry(task: AgentTask, found: Option<HistoryFound>) -> HistoryEntry {
    HistoryEntry {
        title: mask_known_tokens(&task.title).into_owned(),
        id: task.id,
        profile: task.profile,
        mode: task.mode,
        location: task.location,
        project_id: task.project_id,
        workdir: task.workdir,
        closed_ms: task.closed_ms.unwrap_or_default(),
        closed_how: task.closed_how,
        found,
    }
}
