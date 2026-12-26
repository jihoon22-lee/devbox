//! Commit the intention to stop before contacting a child's actor. A missed
//! message can be repeated because the actor checks the marker and the turn.
use super::{ends::in_terminal, seats};
use crate::{AgentTask, chat::store::ChatRow, service::now_ms, store};
#[cfg(test)]
use crate::{AgentsService, chat::actor::ActorMessage, service::Result};
#[cfg(test)]
use devbox_protocol::Internal;
use rusqlite::{OptionalExtension, Transaction, params};

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Halted {
    Stopping,
    Resting,
}

pub(crate) fn pending(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<bool> {
    Ok(marked_at(tx, id)?.is_some())
}

pub(crate) fn marked_at(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<i64>> {
    tx.prepare_cached(
        "SELECT halt_ms FROM agents_children WHERE task=?1 AND state='bound' AND halt_ms IS NOT NULL",
    )?
    .query_row([id], |row| row.get(0)).optional()
}

/// A newly interrupted turn has its own grace period. Replay keeps the stored time.
pub(crate) fn delivered(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE agents_children SET halt_ms=?2 WHERE task=?1 AND state='bound' AND halt_ms IS NOT NULL",
        params![id, now_ms()],
    )?;
    Ok(())
}

pub(crate) fn clear(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE agents_children SET halt_ms=NULL WHERE task=?1 AND halt_ms IS NOT NULL",
        [id],
    )?;
    Ok(())
}

/// Called after both rows reflect this write. An unreachable tool is busy.
pub(crate) fn settled(tx: &Transaction<'_>, task: &AgentTask) -> rusqlite::Result<()> {
    if task.delegated_by.is_some() && pending(tx, &task.id)? && !seats::busy(tx, &task.id)? {
        clear(tx, &task.id)?;
    }
    Ok(())
}

fn mark(tx: &Transaction<'_>, child: &str, at_ms: i64) -> rusqlite::Result<bool> {
    super::send::withhold(tx, None, Some(child))?;
    if !seats::busy(tx, child)? {
        return Ok(false);
    }
    Ok(tx.execute(
        "UPDATE agents_children SET halt_ms=coalesce(halt_ms,?2)
         WHERE task=?1 AND state='bound'",
        params![child, at_ms],
    )? == 1)
}

/// Checked in the same transaction as the marks, before even the queue can be changed.
pub(crate) fn running(tx: &Transaction<'_>, parent: &str) -> rusqlite::Result<Vec<crate::TaskRef>> {
    let mut stmt = tx.prepare(
        "SELECT task, number FROM agents_children
        WHERE parent=?1 AND state='bound' AND task IS NOT NULL ORDER BY number",
    )?;
    let mut running = Vec::new();
    let mut numbers = Vec::new();
    for row in stmt.query_map([parent], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?))
    })? {
        let (id, number) = row?;
        if seats::busy(tx, &id)? {
            let title = store::get(tx, &id)?
                .map(|task| task.title)
                .unwrap_or_default();
            numbers.push(number);
            running.push(crate::TaskRef {
                id,
                title,
                closed: false,
            });
        }
    }
    seats::distinguish(numbers, running.iter_mut().map(|t| &mut t.title));
    Ok(running)
}

pub(crate) fn stop_with_children(
    tx: &Transaction<'_>,
    parent: &mut ChatRow,
    at_ms: i64,
) -> rusqlite::Result<Vec<String>> {
    let id = &parent.id;
    // A direct stop of a child also covers its pending turns and unscoped requests.
    // Only a bound child can be marked. Its parent and siblings are untouched.
    parent.record.announce |= mark(tx, id, at_ms)?;
    let returned = seats::give_back(tx, id, None)?;
    // Settle before this stop marks children: those marks are not effects of earlier calls.
    let tells = super::calls::settle(tx, id, parent.generation, super::calls::Why::Stopped)?;
    parent.record.tells.extend(tells);
    let mut stmt = tx.prepare(
        "SELECT task FROM agents_children
        WHERE parent=?1 AND state='bound' AND task IS NOT NULL ORDER BY number",
    )?;
    let mut children = vec![];
    for child in stmt.query_map([id], |row| row.get::<_, String>(0))? {
        let child = child?;
        if mark(tx, &child, at_ms)? {
            children.push(child);
        }
    }
    parent.record.announce |= returned != 0 || !children.is_empty();
    Ok(children)
}

pub(crate) fn waiting(tx: &Transaction<'_>) -> rusqlite::Result<Vec<String>> {
    tx.prepare(
        "SELECT task FROM agents_children
        WHERE state='bound' AND task IS NOT NULL AND halt_ms IS NOT NULL",
    )?
    .query_map([], |r| r.get(0))?
    .collect()
}

// Only the fixture stops a child by ID. Real calls check the parent's grant and
// store the reply with the marker in halt_from.
#[cfg(test)]
impl AgentsService {
    /// Stop one bound child. A terminal continuation belongs to the user.
    pub(crate) async fn halt(&self, child: &str) -> Result<Halted> {
        let id = child.to_owned();
        let (marked, _) = self
            .db
            .write(move |tx| {
                let Some(task) = store::get(tx, &id)? else {
                    return Ok(false);
                };
                if in_terminal(&task) {
                    return Ok(false);
                }
                mark(tx, &id, now_ms())
            })
            .await
            .internal("mark child for interruption")?;
        if !marked {
            return Ok(Halted::Resting);
        }
        self.chats
            .ask(child, |reply| ActorMessage::Halt { reply })
            .await?;
        let id = child.to_owned();
        let waiting = self
            .db
            .read(move |tx| pending(tx, &id))
            .await
            .internal("check child interruption")?;
        Ok(if waiting {
            Halted::Stopping
        } else {
            Halted::Resting
        })
    }
}

/// The marker and reply commit together, before an actor can clear the marker.
pub(super) fn halt_from(
    tx: &Transaction<'_>,
    from: &seats::Caller,
    number: u32,
) -> rusqlite::Result<std::result::Result<Option<String>, seats::No>> {
    use seats::No;
    if let Err(no) = seats::may(tx, from)? {
        return Ok(Err(no));
    }
    let Some(id) = super::result::child(tx, &from.parent, number)? else {
        return Ok(Err(No::UnknownChild));
    };
    let Some(task) = store::get(tx, &id)? else {
        return Ok(Err(No::UnknownChild));
    };
    if task.delegated_by.as_ref() != Some(&from.parent) {
        return Ok(Err(No::UnknownChild));
    }
    if in_terminal(&task) {
        return Ok(Err(No::InTerminal));
    }
    if !mark(tx, &id, now_ms())? {
        return Ok(Ok(None));
    }
    super::calls::answer(tx, from, "Stopping.")?;
    Ok(Ok(Some(id)))
}
