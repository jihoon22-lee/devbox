//! `agents.timeline`: pages of a conversation's items, and what changed since a number.

use super::live::LiveCopy;
use super::model::*;
use super::store::item_row;
use crate::{
    model::AgentsError,
    service::{AgentsService, Result},
};
use devbox_core::log::place_only;
use devbox_harness::model::{ChatItemBody, RequestState};
use devbox_protocol::{Fail, Internal};
use rusqlite::{OptionalExtension, Transaction, params};

const DEFAULT_LIMIT: u32 = 100;
const MAX_LIMIT: u32 = 200;
/// A page ends before its bodies pass this; it always holds one.
const PAGE_BYTES: usize = 1024 * 1024;
/// So the one item a page always holds is bounded too: a larger one is shown as hidden. Far
/// below the frame limit, which would end the app's whole connection.
const ITEM_BYTES: usize = 4 * 1024 * 1024;

fn page(
    tx: &Transaction<'_>,
    request: &GetTimeline,
    limit: usize,
    mut live: LiveCopy,
) -> rusqlite::Result<std::result::Result<ChatTimeline, AgentsError>> {
    let id = request.id.as_str();
    // Its own column: the conversation's record may be unreadable.
    let change: Option<i64> = tx
        .query_row("SELECT change FROM agents_chats WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?;
    let Some(change) = change else {
        let task = tx
            .query_row("SELECT 1 FROM agents_tasks WHERE id=?1", [id], |_| Ok(()))
            .optional()?;
        return Ok(Err(match task {
            Some(()) => AgentsError::NotChat {},
            None => AgentsError::NotFound { id: id.into() },
        }));
    };
    let number = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
    let (sql, from) = match request.after_change {
        Some(after) => (
            "SELECT position,key,change,kind,open,body FROM agents_items WHERE chat=?1 AND change>?2 ORDER BY change LIMIT ?3",
            number(after),
        ),
        None => (
            "SELECT position,key,change,kind,open,body FROM agents_items WHERE chat=?1 AND position<?2 ORDER BY position DESC LIMIT ?3",
            request.before.map_or(i64::MAX, number),
        ),
    };
    let mut statement = tx.prepare_cached(sql)?;
    // One row beyond the page tells whether there is more.
    let mut rows = statement.query(params![id, from, limit as i64 + 1])?;
    let (mut items, mut bytes, mut last, mut more) = (Vec::new(), 0, 0, false);
    while let Some(row) = rows.next()? {
        if items.len() == limit {
            more = true;
            break;
        }
        let (row, row_change, mut size) = item_row(row)?;
        let mut item = TimelineItem {
            own: row.stored.own,
            by_parent: row.stored.by_parent,
            position: row.position,
            at_ms: row.stored.at_ms,
            turn: row.stored.turn,
            open: row.open,
            body: row.stored.item,
            part: row.stored.part,
            shown: None,
        };
        if item.open {
            let mut text = String::new();
            let mut part = item.part;
            for (number, piece) in live.remove(&item.position).unwrap_or_default() {
                if number > part {
                    text.push_str(&piece);
                    part = number;
                }
            }
            if part > item.part && item.body.append(&text) {
                item.part = part;
                // Appending keeps a body within its limits, so it is measured again.
                size = serde_json::to_vec(&item.body).map_or(usize::MAX, |body| body.len());
            }
        }
        if size > ITEM_BYTES {
            let name = item.body.kind().to_owned();
            size = name.len();
            item.body = ChatItemBody::Hidden { name };
        }
        item.shown = match &item.body {
            ChatItemBody::Request(request) if item.open && request.state == RequestState::Open => {
                Some(request.shown())
            }
            _ => None,
        };
        if !items.is_empty() && bytes + size > PAGE_BYTES {
            more = true;
            break;
        }
        bytes += size;
        last = row_change;
        items.push(item);
    }
    items.sort_by_key(|item| item.position);
    let change = match request.after_change {
        Some(_) if more => last,
        _ => change.max(0) as u64,
    };
    Ok(Ok(ChatTimeline {
        items,
        change,
        more,
    }))
}

impl AgentsService {
    pub async fn timeline(&self, request: GetTimeline) -> Result<ChatTimeline> {
        let limit = request.limit.unwrap_or(DEFAULT_LIMIT);
        if (request.before.is_some() && request.after_change.is_some())
            || !(1..=MAX_LIMIT).contains(&limit)
        {
            return Err(AgentsError::InvalidInput.into());
        }
        // The copy first, then the rows. The other order loses text that is saved in between.
        let live = self.live.copy(&request.id);
        #[cfg(test)]
        self.live.copied().await;
        self.db
            .read(move |tx| {
                // The page joins conversation text, which a panic's message could quote.
                let _place = place_only();
                page(tx, &request, limit as usize, live)
            })
            .await
            .internal("read conversation timeline")?
            .map_err(Fail::Domain)
    }
}
