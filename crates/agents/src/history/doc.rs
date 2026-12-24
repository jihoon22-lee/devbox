//! What of a closed task can be found, read from `devbox.db`. Nothing here fails for a row that
//! cannot be read: one such task must not hide the others.

use super::HistoryPart;
use crate::{chat::store::item_row, model::AgentTask};
use devbox_harness::model::ChatItemBody;
use devbox_search::text::{grams, indexed_text};
use devbox_secrets::patterns::mask_known_tokens;
use rusqlite::{OptionalExtension, Row, Transaction, params};
use sha2::{Digest, Sha256};

/// How much of a task one write takes, so that the notes can write in between.
pub(super) const BATCH_ROWS: usize = 500;
const BATCH_BYTES: usize = 4 * 1024 * 1024;

pub(super) const TITLE: i64 = 0;
const FIRST: i64 = 1;
const LATER: i64 = 2;
const ITEM: i64 = 3;

/// Where one text of a task is, in the order of its rows in the index: the title, the first
/// instruction, later ones by their number, the items of a conversation by their position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Place {
    pub part: i64,
    pub position: i64,
}

/// A text as the index takes it.
pub(super) struct Text {
    pub place: Place,
    pub words: String,
    pub grams: String,
}

/// The next texts of a task.
pub(super) struct Page {
    /// Says whether the index has the task as it is now.
    pub stamp: String,
    pub closed_ms: i64,
    pub profile: String,
    pub project: Option<String>,
    pub texts: Vec<Text>,
    pub last: bool,
    bytes: usize,
}

impl Page {
    /// Whether the text was taken. A full page takes no more, an empty one takes any.
    fn take(&mut self, place: Place, text: &str) -> bool {
        let text = mask_known_tokens(text);
        if text.trim().is_empty() {
            return true;
        }
        if self.texts.len() == BATCH_ROWS
            || (!self.texts.is_empty() && self.bytes + text.len() > BATCH_BYTES)
        {
            return false;
        }
        self.bytes += text.len();
        self.texts.push(Text {
            place,
            words: indexed_text(&text).into_owned(),
            grams: grams(&text),
        });
        true
    }
}

/// The title as bytes: neither its type nor broken UTF-8 may fail the query.
const CLOSED: &str = "SELECT t.id, ifnull(t.closed_ms,0),
  CAST(CASE WHEN json_valid(t.body) THEN json_extract(t.body,'$.title') END AS BLOB), ifnull(c.change,0)
  FROM agents_tasks t LEFT JOIN agents_chats c ON c.id=t.id WHERE t.state='closed'";

/// A closed task's ID, stamp and time. The only place that makes a stamp.
fn stamped(row: &Row<'_>) -> rusqlite::Result<(String, String, i64)> {
    let closed_ms: i64 = row.get(1)?;
    let title: Option<Vec<u8>> = row.get(2)?;
    let change: i64 = row.get(3)?;
    let title = format!("{:x}", Sha256::digest(title.unwrap_or_default()));
    let stamp = format!("{closed_ms}:{change}:{}", &title[..16]);
    Ok((row.get(0)?, stamp, closed_ms))
}

/// Every closed task with its stamp, the last closed first.
pub(super) fn closed(tx: &Transaction<'_>) -> rusqlite::Result<Vec<(String, String)>> {
    tx.prepare(&format!("{CLOSED} ORDER BY 2 DESC, t.id DESC"))?
        .query_map([], |row| stamped(row).map(|(id, stamp, _)| (id, stamp)))?
        .collect()
}

/// The stamp of one task. `None` when it is gone or not closed.
pub(super) fn stamp(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<String>> {
    Ok(one(tx, id)?.map(|(_, stamp, _)| stamp))
}

fn one(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<(String, String, i64)>> {
    tx.prepare_cached(&format!("{CLOSED} AND t.id=?1"))?
        .query_row([id], stamped)
        .optional()
}

/// The closed task, unless this version cannot read it.
pub(super) fn task(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<AgentTask>> {
    let body: Option<Vec<u8>> = tx
        .prepare_cached(
            "SELECT CAST(body AS BLOB) FROM agents_tasks WHERE id=?1 AND state='closed'",
        )?
        .query_row([id], |row| row.get(0))
        .optional()?;
    Ok(body.and_then(|body| serde_json::from_slice(&body).ok()))
}

/// What the task itself holds. The first instruction of a conversation is one of its items, if it
/// got that far.
fn own<'a>(tx: &Transaction<'_>, task: &'a AgentTask) -> rusqlite::Result<Vec<(Place, &'a str)>> {
    let told: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM agents_items WHERE chat=?1 AND kind='user')",
        [&task.id],
        |row| row.get(0),
    )?;
    let place = |part, position| Place { part, position };
    let mut texts = vec![(place(TITLE, 0), task.title.as_str())];
    if !told {
        texts.push((place(FIRST, 0), task.prompt.as_str()));
    }
    let later = task.follow_ups.iter().enumerate();
    texts.extend(later.map(|(at, follow_up)| (place(LATER, at as i64), follow_up.text.as_str())));
    Ok(texts)
}

/// The two kinds of item that can be found.
fn said(body: ChatItemBody) -> Option<(HistoryPart, String)> {
    match body {
        ChatItemBody::User { text, .. } => Some((HistoryPart::Instruction, text)),
        ChatItemBody::Answer { text, .. } => Some((HistoryPart::Answer, text)),
        _ => None,
    }
}

/// The texts behind `after`, as many as one write takes. `None` when the task is gone or not
/// closed. One that cannot be read has no texts.
pub(super) fn page(
    tx: &Transaction<'_>,
    id: &str,
    after: Option<Place>,
) -> rusqlite::Result<Option<Page>> {
    let Some((_, stamp, closed_ms)) = one(tx, id)? else {
        return Ok(None);
    };
    let task = task(tx, id)?;
    let mut page = Page {
        stamp,
        closed_ms,
        profile: task.as_ref().map(|t| t.profile.clone()).unwrap_or_default(),
        project: task.as_ref().and_then(|t| t.project_id.clone()),
        texts: vec![],
        last: true,
        bytes: 0,
    };
    let Some(task) = task else {
        return Ok(Some(page));
    };
    let from = after.filter(|after| after.part == ITEM);
    if from.is_none() {
        for (place, text) in own(tx, &task)? {
            if after.is_none_or(|after| place > after) && !page.take(place, text) {
                page.last = false;
                return Ok(Some(page));
            }
        }
    }
    let mut statement = tx.prepare_cached(
        "SELECT position,key,change,kind,open,body FROM agents_items WHERE chat=?1 AND position>?2 AND kind IN ('user','answer') ORDER BY position",
    )?;
    let from = from.map_or(i64::MIN, |from| from.position);
    let mut rows = statement.query(params![id, from])?;
    while let Some(row) = rows.next()? {
        let (item, ..) = item_row(row)?;
        let place = Place {
            part: ITEM,
            position: item.position as i64,
        };
        if let Some((_, text)) = said(item.stored.item)
            && !page.take(place, &text)
        {
            page.last = false;
            break;
        }
    }
    Ok(Some(page))
}

/// The text at `place` as it is now, masked.
pub(super) fn text(
    tx: &Transaction<'_>,
    task: &AgentTask,
    place: Place,
) -> rusqlite::Result<Option<(HistoryPart, String)>> {
    let found = match place.part {
        TITLE => Some((HistoryPart::Title, task.title.clone())),
        FIRST => Some((HistoryPart::Instruction, task.prompt.clone())),
        LATER => usize::try_from(place.position)
            .ok()
            .and_then(|at| task.follow_ups.get(at))
            .map(|follow_up| (HistoryPart::Instruction, follow_up.text.clone())),
        _ => tx
            .prepare_cached(
                "SELECT position,key,change,kind,open,body FROM agents_items WHERE chat=?1 AND position=?2",
            )?
            .query_row(params![task.id, place.position], item_row)
            .optional()?
            .and_then(|(item, ..)| said(item.stored.item)),
    };
    Ok(found.map(|(part, text)| (part, mask_known_tokens(&text).into_owned())))
}

impl Place {
    /// The conversation's row, for a text that is one.
    pub fn row(self) -> Option<u64> {
        (self.part == ITEM).then_some(self.position.max(0) as u64)
    }
}
