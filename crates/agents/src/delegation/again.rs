//! A child keeps its start, but has to find room each time it wakes.
use super::{PairPlace, RUNNING, seats, store::delegation, workers::workers};
use crate::{AgentsError, PauseReason, TaskRef, store};
use devbox_harness::rights::Rights;
use rusqlite::{OptionalExtension, Transaction};
use std::path::Path;

#[derive(Debug)]
pub(crate) enum Full {
    Seats(Vec<crate::RunningSeat>),
    Folder(TaskRef),
}

impl Full {
    pub(crate) fn pause(&self) -> PauseReason {
        match self {
            Self::Seats(_) => PauseReason::Seats,
            Self::Folder(_) => PauseReason::Folder,
        }
    }
}

impl From<Full> for AgentsError {
    fn from(full: Full) -> Self {
        match full {
            Full::Seats(running) => Self::SeatsFull {
                running,
                limit: RUNNING,
            },
            Full::Folder(task) => Self::FolderShared { task },
        }
    }
}

pub(crate) const CHILD: &str =
    "SELECT line,parent FROM agents_children WHERE task=?1 AND state='bound'";

/// Only a bound child with an open parent in the family is limited. The user's own
/// instructions need neither permission to delegate nor a remaining start.
pub(crate) fn room(tx: &Transaction<'_>, task: &str) -> rusqlite::Result<Result<(), Full>> {
    let child = tx
        .prepare_cached(CHILD)?
        .query_row([task], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .optional()?;
    let Some((line, parent)) = child else {
        return Ok(Ok(()));
    };
    let siblings = super::ends::sibling_lines(tx, &parent, &line)?;
    let mut open = tx.prepare_cached(
        "SELECT 1 FROM agents_delegation d JOIN agents_tasks t ON t.id=d.parent
         WHERE d.line=?1 AND t.state<>'closed'",
    )?;
    let local = open.exists([&line])?;
    let mut limited = local;
    for sibling in &siblings {
        limited = limited || open.exists([sibling])?;
    }
    if !limited {
        return Ok(Ok(()));
    }
    let mut running = seats::running(tx, &line, Some(task))?;
    for sibling in siblings {
        running.extend(seats::running(tx, &sibling, Some(task))?);
    }
    if running.len() >= RUNNING as usize {
        return Ok(Err(Full::Seats(running)));
    }
    // The target may have been removed, or sharing confirmed since the start.
    if local
        && let Some(row) = delegation(tx, &parent)?
        && !row.stored.pairs.is_empty()
    {
        let bound = seats::bound(tx, task)?;
        let pair = bound.confirmed.pair;
        if matches!(pair.place, PairPlace::Folder { .. })
            && pair.step > Rights::Reads
            && let Some(current) = row.stored.pairs.iter().find(|p| p.pair.id == bound.pair)
            && !(current.pair.shared && current.pair.place == pair.place && !current.unknown())
        {
            let child = store::get(tx, task)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
            if let Some(worker) = workers(tx, Path::new(&child.workdir), Some(&line), Some(task))?
                .into_iter()
                .find(|w| w.runs)
            {
                return Ok(Err(Full::Folder(worker.task)));
            }
        }
    }
    Ok(Ok(()))
}

/// Check both directions of the relationship before ending an idle process.
pub(crate) fn partner(tx: &Transaction<'_>, task: &str) -> rusqlite::Result<bool> {
    let mut stmt = tx.prepare(
        "SELECT task FROM agents_children WHERE parent=?1 AND state='bound' AND task IS NOT NULL
         UNION ALL SELECT parent FROM agents_children WHERE task=?1 AND state='bound'",
    )?;
    for id in stmt.query_map([task], |row| row.get::<_, String>(0))? {
        if seats::busy(tx, &id?)? {
            return Ok(true);
        }
    }
    Ok(false)
}
