//! `agents.timeline`: pages of a conversation's items, and what changed since a number.

use super::live::LiveCopy;
use super::model::*;
use super::store::item_row;
use super::text_resume::{self, Stream};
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
    epoch: Option<uuid::Uuid>,
    mut live: LiveCopy,
) -> rusqlite::Result<std::result::Result<ChatTimeline, AgentsError>> {
    let id = request.id.as_str();
    // Its own column: the conversation's record may be unreadable.
    let state: Option<(i64, u32)> = tx
        .query_row(
            "SELECT change,generation FROM agents_chats WHERE id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((change, generation)) = state else {
        let task = tx
            .query_row("SELECT 1 FROM agents_tasks WHERE id=?1", [id], |_| Ok(()))
            .optional()?;
        return Ok(Err(match task {
            Some(()) => AgentsError::NotChat {},
            None => AgentsError::NotFound { id: id.into() },
        }));
    };
    let stream = epoch.map(|epoch| Stream {
        id,
        epoch,
        generation,
    });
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
    let mut read_item = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(TimelineItem, u64, usize)> {
        let (mut row, row_change, mut size) = item_row(row)?;
        let mut bound = size;
        let origin = text_resume::origin(&row).unwrap_or(row_change);
        let joined = row.open
            && live.remove(&row.position).is_some_and(|pieces| {
                // Escaping a new byte can cost at most six JSON bytes. Avoid
                // encoding a whole megabyte just to measure a short suffix.
                for (_, piece) in &pieces {
                    bound = bound.saturating_add(piece.len().saturating_mul(6));
                }
                text_resume::append(&mut row, pieces)
            });
        let tail = row.stored.tail;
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
            continuation: None,
            after_part: None,
        };
        let resume = request.resume.iter().find(|r| r.position == item.position);
        let checked = joined && (bound > ITEM_BYTES || resume.is_none());
        if checked {
            size = serde_json::to_vec(&item.body).map_or(usize::MAX, |body| body.len());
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

        let suffix = stream
            .as_ref()
            .is_some_and(|stream| stream.project(&mut item, origin, tail, joined, resume));
        if suffix || (joined && !checked) {
            size = serde_json::to_vec(&item.body).map_or(usize::MAX, |body| body.len());
        }
        Ok((item, row_change, size))
    };
    while let Some(row) = rows.next()? {
        if items.len() == limit {
            more = true;
            break;
        }
        let (item, row_change, size) = read_item(row)?;
        if !items.is_empty() && bytes + size > PAGE_BYTES {
            more = true;
            break;
        }
        bytes += size;
        last = row_change;
        items.push(item);
    }
    // Uncommitted pieces do not advance the change number. Check the
    // requested open positions in this same snapshot. Missing or oversized
    // extras are read with the ordinary single-row fallback by the reader.
    if !more
        && !request.resume.is_empty()
        && let Some(after) = request.after_change
    {
        let mut one = tx.prepare_cached(
            "SELECT position,key,change,kind,open,body FROM agents_items WHERE chat=?1 AND position=?2 AND change<=?3",
        )?;
        for known in &request.resume {
            if items.len() >= limit {
                break;
            }
            if items.iter().any(|item| item.position == known.position) {
                continue;
            }
            if let Some((item, _, size)) = one
                .query_row(
                    params![id, number(known.position), number(after)],
                    &mut read_item,
                )
                .optional()?
                && (items.is_empty() || bytes.saturating_add(size) <= PAGE_BYTES)
            {
                bytes = bytes.saturating_add(size);
                items.push(item);
            }
        }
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
            || (!request.resume.is_empty() && request.after_change.is_none())
            || request.resume.len() > 16
            || request
                .resume
                .iter()
                .any(|r| r.continuation.len() > 256 || r.position == 0)
            || !(1..=MAX_LIMIT).contains(&limit)
        {
            return Err(AgentsError::InvalidInput.into());
        }
        // Copy first so a commit between the copy and the read cannot
        // lose text. A replay can replace those very pieces. Read once
        // more, then use only durable full rows if replays keep racing us.
        let mut retries = 0;
        loop {
            let (epoch, live) = if retries < 2 {
                let (epoch, live) = self.live.copy(&request.id);
                (Some(epoch), live)
            } else {
                (None, LiveCopy::new())
            };
            #[cfg(test)]
            self.live.copied().await;
            let query = request.clone();
            let result = self
                .db
                .read(move |tx| {
                    let _place = place_only();
                    page(tx, &query, limit as usize, epoch, live)
                })
                .await
                .internal("read conversation timeline")?;
            if epoch.is_none_or(|e| self.live.current(&request.id, e)) {
                return result.map_err(Fail::Domain);
            }
            retries += 1;
        }
    }
}
