//! The index of past tasks in `index.db`, and the one task that writes it.
//!
//! All it does is look at a task again: a closed one is put in anew, any other is taken out. A
//! task's row in `history_tasks` is there before its texts and until after them, and has no stamp
//! until all of them are in. So whatever is cut off, the next comparison finds it.

use super::doc::{self, BATCH_ROWS, Page, Place, TITLE};
#[cfg(test)]
use super::test_fixture::Hold;
use crate::{AgentsChangedTopic, model::AgentsChanged, service::Result};
use devbox_core::{CoreError, Db, Hub, HubMessage, HubReceiver, IndexDb, log::place_only};
use devbox_protocol::{Fail, Internal, Topic};
use futures::FutureExt;
use rusqlite::{Transaction, params};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot},
    time::Instant,
};
use tokio_util::task::AbortOnDropHandle;

const VERSION: u32 = 1;
/// The texts themselves are not kept. An empty stamp says that a task is not all in yet.
/// Parts are those of [`Place`].
const SCHEMA: &str = "
CREATE TABLE history_tasks (task TEXT PRIMARY KEY, stamp TEXT NOT NULL,
  closed_ms INTEGER NOT NULL, profile TEXT NOT NULL, project TEXT) WITHOUT ROWID;
CREATE INDEX history_tasks_closed ON history_tasks(closed_ms DESC, task DESC);
CREATE TABLE history_rows (id INTEGER PRIMARY KEY, task TEXT NOT NULL, part INTEGER NOT NULL, position INTEGER NOT NULL);
CREATE INDEX history_rows_task ON history_rows(task);
CREATE VIRTUAL TABLE history_fts USING fts5(title, body, grams, tokenize='unicode61', content='', contentless_delete=1);
CREATE TABLE history_upkeep (one INTEGER PRIMARY KEY CHECK (one = 1), due INTEGER NOT NULL, ran_ms INTEGER NOT NULL);";

enum Ask {
    /// Put these tasks in again, whatever their stamp says. Answers whether all went well.
    Look(Vec<String>, oneshot::Sender<bool>),
    /// Answers when every change told of until now is in.
    CaughtUp(oneshot::Sender<()>),
}

pub(crate) struct HistoryIndex {
    pub(super) db: IndexDb,
    asks: mpsc::UnboundedSender<Ask>,
    filling: Arc<AtomicBool>,
    #[cfg(test)]
    pub(super) hold: Hold,
    _worker: AbortOnDropHandle<()>,
}

impl HistoryIndex {
    /// Returns before anything is compared or put in.
    /// With `halts`, for a test, it stands still for ever after a batch that is not a task's last.
    pub(crate) fn start(db: Db, index: IndexDb, hub: &Hub, halts: bool) -> Result<Self> {
        index
            .ensure_domain("history", VERSION, SCHEMA)
            .internal("open the index of past tasks")?;
        let (asks, asked) = mpsc::unbounded_channel();
        let filling = Arc::new(AtomicBool::new(true));
        #[cfg(test)]
        let hold = Hold::default();
        let worker = Worker {
            db,
            index: index.clone(),
            // Before the first comparison reads: a task that closes meanwhile is in one of the two.
            changes: hub.subscribe(AgentsChangedTopic::NAME),
            asked,
            filling: filling.clone(),
            compare: true,
            waiting: VecDeque::new(),
            current: None,
            owed: false,
            waiters: vec![],
            failures: 0,
            retry_at: None,
            halts,
            #[cfg(test)]
            hold: hold.clone(),
        };
        Ok(Self {
            db: index,
            asks,
            filling,
            #[cfg(test)]
            hold,
            _worker: AbortOnDropHandle::new(tokio::spawn(worker.run())),
        })
    }

    /// Looks at these tasks again, for a change that nobody is told of.
    pub(crate) async fn look_again(&self, ids: &[String]) -> Result<()> {
        let (reply, answered) = oneshot::channel();
        let _ = self.asks.send(Ask::Look(ids.to_vec(), reply));
        match answered.await {
            Ok(true) => Ok(()),
            _ => Err(Fail::Internal("index past tasks: not all are in".into())),
        }
    }

    /// Whether every change told of before this call is in the index, waiting for it no longer
    /// than `within`.
    pub(crate) async fn caught_up(&self, within: Duration) -> bool {
        let (reply, answered) = oneshot::channel();
        let _ = self.asks.send(Ask::CaughtUp(reply));
        matches!(tokio::time::timeout(within, answered).await, Ok(Ok(())))
    }

    /// Whether the index still lacks something it knows of.
    pub(super) fn filling(&self) -> bool {
        self.filling.load(Ordering::Acquire)
    }
}

/// A task that is being put in, a batch at a time.
struct Fill {
    id: String,
    /// The last text that is in, and the stamp of the task when its first ones were read: a title
    /// that changes meanwhile must not pass for the one that was put in.
    begun: Option<(Place, String)>,
}

impl Fill {
    fn new(id: String) -> Self {
        Self { id, begun: None }
    }
}

struct Worker {
    db: Db,
    index: IndexDb,
    changes: HubReceiver,
    asked: mpsc::UnboundedReceiver<Ask>,
    filling: Arc<AtomicBool>,
    /// Every task has to be compared.
    compare: bool,
    waiting: VecDeque<String>,
    current: Option<Fill>,
    /// A change that was told of is among what waits.
    owed: bool,
    /// Those who wait until nothing is owed.
    waiters: Vec<oneshot::Sender<()>>,
    failures: usize,
    retry_at: Option<Instant>,
    halts: bool,
    #[cfg(test)]
    hold: Hold,
}

impl Worker {
    async fn run(mut self) {
        loop {
            // Whoever asks waits for one batch at most.
            while let Ok(ask) = self.asked.try_recv() {
                self.answer(ask).await;
            }
            self.take_changes(None).await;
            let rests = self.retry_at.filter(|at| *at > Instant::now());
            if rests.is_none() && self.step().await {
                continue;
            }
            tokio::select! {
                ask = self.asked.recv() => match ask {
                    Some(ask) => self.answer(ask).await,
                    None => return,
                },
                change = self.changes.recv() => match change {
                    Some(change) => self.take_changes(Some(change)).await,
                    None => return,
                },
                () = tokio::time::sleep_until(rests.unwrap_or_else(Instant::now)), if rests.is_some() => {}
            }
        }
    }

    async fn answer(&mut self, ask: Ask) {
        match ask {
            Ask::Look(ids, reply) => {
                let _ = reply.send(self.look(ids).await);
            }
            Ask::CaughtUp(reply) => {
                self.take_changes(None).await;
                self.waiters.retain(|reply| !reply.is_closed());
                self.waiters.push(reply);
                self.settle();
            }
        }
    }

    /// Puts in what the hub has told of by now, `first` and all that waits behind it.
    async fn take_changes(&mut self, first: Option<HubMessage>) {
        let (mut ids, mut missed) = (BTreeSet::new(), false);
        let mut next = first;
        loop {
            match next {
                Some(HubMessage::Event { payload, .. }) => {
                    match serde_json::from_str::<AgentsChanged>(&payload) {
                        Ok(changed) => {
                            ids.insert(changed.id);
                        }
                        Err(_) => missed = true,
                    }
                }
                Some(HubMessage::Resync) => missed = true,
                None => {}
            }
            next = match self.changes.recv().now_or_never() {
                Some(Some(change)) => Some(change),
                _ => break,
            };
        }
        if !missed {
            if ids.is_empty() {
                return;
            }
            if let Ok(ids) = self.differing(Some(ids)).await {
                self.look(ids).await;
                return;
            }
        }
        // What changed is not known, so everything is compared.
        self.compare = true;
        self.owed = true;
        self.step().await;
    }

    /// The next piece of what waits. False when nothing does.
    async fn step(&mut self) -> bool {
        if self.compare {
            match self.differing(None).await {
                Ok(ids) => {
                    self.compare = false;
                    self.current = None;
                    self.waiting = ids.into();
                }
                Err(error) => self.failed(None, &error),
            }
        } else if let Some(fill) = self
            .current
            .take()
            .or_else(|| self.waiting.pop_front().map(Fill::new))
        {
            self.fill(fill).await;
        } else {
            return false;
        }
        self.settle();
        true
    }

    async fn fill(&mut self, mut fill: Fill) {
        match self.batch(&mut fill).await {
            Ok(true) => self.went(),
            Ok(false) => {
                self.current = Some(fill);
                if self.halts {
                    std::future::pending::<()>().await;
                }
            }
            Err(error) => {
                self.failed(Some(&fill.id), &error);
                self.waiting.push_back(fill.id);
            }
        }
    }

    /// Looks at these tasks at once and to the end. Whether all went well.
    async fn look(&mut self, ids: Vec<String>) -> bool {
        let mut all = true;
        for id in ids {
            // Its rows are about to be written anew.
            self.current.take_if(|current| current.id == id);
            let mut fill = Fill::new(id);
            let done = loop {
                match self.batch(&mut fill).await {
                    Ok(true) => break Ok(()),
                    Ok(false) => {}
                    Err(error) => break Err(error),
                }
            };
            if let Err(error) = done {
                self.failed(Some(&fill.id), &error);
                self.waiting.push_back(fill.id);
                self.owed = true;
                all = false;
            } else {
                self.went();
            }
        }
        self.settle();
        all
    }

    fn settle(&mut self) {
        let unfinished = self.compare || self.current.is_some() || !self.waiting.is_empty();
        self.owed &= unfinished;
        self.filling.store(unfinished, Ordering::Release);
        if !self.owed {
            for reply in self.waiters.drain(..) {
                let _ = reply.send(());
            }
        }
    }

    /// A whole task is in. A single batch says nothing: the next one may fail every time.
    fn went(&mut self) {
        self.failures = 0;
        self.retry_at = None;
    }

    /// 1 s, 2 s, 5 s, 10 s, then every 30 s.
    fn failed(&mut self, task: Option<&str>, error: &CoreError) {
        let seconds = [1, 2, 5, 10].get(self.failures).copied().unwrap_or(30);
        self.failures += 1;
        self.retry_at = Some(Instant::now() + Duration::from_secs(seconds));
        let (sqlite, extended) = codes(error);
        tracing::warn!(
            task,
            failures = self.failures,
            sqlite,
            extended,
            "past tasks were not indexed; trying again"
        );
    }

    /// Of `ids`, or of all tasks, those the index does not have as they are now: first the ones
    /// it should not have, then the last closed.
    async fn differing(
        &self,
        ids: Option<BTreeSet<String>>,
    ) -> std::result::Result<Vec<String>, CoreError> {
        let asked = ids.clone();
        let mut stored: BTreeMap<String, String> = self
            .index
            .read(move |tx| {
                let row = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?));
                let Some(ids) = asked else {
                    return tx
                        .prepare("SELECT task,stamp FROM history_tasks")?
                        .query_map([], row)?
                        .collect();
                };
                let mut one =
                    tx.prepare_cached("SELECT task,stamp FROM history_tasks WHERE task=?1")?;
                let mut found = BTreeMap::new();
                for id in ids {
                    found.extend(
                        one.query_map([id], row)?
                            .collect::<rusqlite::Result<Vec<_>>>()?,
                    );
                }
                Ok(found)
            })
            .await?;
        let closed: Vec<(String, String)> = self
            .db
            .read(move |tx| {
                let Some(ids) = ids else {
                    return doc::closed(tx);
                };
                let stamped = ids.into_iter().filter_map(|id| {
                    let stamp = doc::stamp(tx, &id).transpose()?;
                    Some(stamp.map(|stamp| (id, stamp)))
                });
                stamped.collect()
            })
            .await?;
        let other: Vec<String> = closed
            .into_iter()
            .filter(|(id, stamp)| stored.remove(id).as_ref() != Some(stamp))
            .map(|(id, _)| id)
            .collect();
        Ok(stored.into_keys().chain(other).collect())
    }

    /// Deletes a batch of the texts that the last version of the task left, if there are that many.
    /// Fewer go in the write that brings the next ones, so that a search finds one or the other.
    async fn make_room(&self, id: &str) -> std::result::Result<bool, CoreError> {
        let asked = id.to_owned();
        let many: bool = self
            .index
            .read(move |tx| {
                tx.query_row(
                    "SELECT count(*)=?2 FROM (SELECT 1 FROM history_rows WHERE task=?1 LIMIT ?2)",
                    params![asked, BATCH_ROWS as i64],
                    |row| row.get(0),
                )
            })
            .await?;
        if !many {
            return Ok(false);
        }
        #[cfg(test)]
        self.hold.batch().await;
        let id = id.to_owned();
        self.index
            .write(move |tx| {
                tx.execute("UPDATE history_tasks SET stamp='' WHERE task=?1", [&id])?;
                clear(tx, &id)
            })
            .await?;
        Ok(true)
    }

    /// One write of one task. Whether the task is done.
    async fn batch(&self, fill: &mut Fill) -> std::result::Result<bool, CoreError> {
        let id = fill.id.clone();
        let after = fill.begun.as_ref().map(|(place, _)| *place);
        // Before the texts are read, masked and split: that is much work to do for each batch.
        if after.is_none() && self.make_room(&id).await? {
            return Ok(false);
        }
        let page = self
            .db
            .read(move |tx| {
                // A panic's message could quote the conversation.
                let _place = place_only();
                doc::page(tx, &id, after)
            })
            .await?;
        #[cfg(test)]
        self.hold.batch().await;
        let id = fill.id.clone();
        let Some(page) = page else {
            return self.index.write(move |tx| take_out(tx, &id)).await;
        };
        let last = page.last;
        let reached = page.texts.last().map(|text| text.place);
        let stamp = match &fill.begun {
            Some((_, stamp)) => stamp.clone(),
            None => page.stamp.clone(),
        };
        let done = last.then(|| stamp.clone());
        self.index
            .write(move |tx| {
                let _place = place_only();
                put(tx, &id, &page, after.is_none(), done.as_deref())
            })
            .await?;
        if last {
            // It may have been deleted since its texts were read. Then the next batch takes it out.
            let id = fill.id.clone();
            return self
                .db
                .read(move |tx| Ok(doc::stamp(tx, &id)?.is_some()))
                .await;
        }
        fill.begun = reached.map(|place| (place, stamp));
        Ok(false)
    }
}

/// SQLite's numbers for what went wrong, the primary and the extended one. Its text can quote what
/// was searched for or name a folder.
pub(super) fn codes(error: &CoreError) -> (Option<i32>, Option<i32>) {
    let CoreError::Db(error) = error else {
        return (None, None);
    };
    let extended = error.sqlite_error().map(|error| error.extended_code);
    (extended.map(|code| code & 0xff), extended)
}

/// Deletes up to a batch of the task's rows. How many there were: less than a batch are the last.
fn clear(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<usize> {
    let rows: Vec<i64> = tx
        .prepare_cached("SELECT id FROM history_rows WHERE task=?1 LIMIT ?2")?
        .query_map(params![id, BATCH_ROWS as i64], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for row in &rows {
        tx.prepare_cached("DELETE FROM history_fts WHERE rowid=?1")?
            .execute([row])?;
        tx.prepare_cached("DELETE FROM history_rows WHERE id=?1")?
            .execute([row])?;
    }
    Ok(rows.len())
}

/// Whether nothing of the task is left. Its words are not found anymore but still stand in the
/// search table until [`HistoryIndex::tidy`], so the same write says that this is due. That is
/// so without rows too: [`put`] may have just cleared them for the next version of the texts.
fn take_out(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<bool> {
    let rows = clear(tx, id)?;
    let cleared = rows < BATCH_ROWS;
    let known = cleared && tx.execute("DELETE FROM history_tasks WHERE task=?1", [id])? > 0;
    if rows > 0 || known {
        tx.execute(
            "INSERT INTO history_upkeep(one,due,ran_ms) VALUES(1,1,0) ON CONFLICT(one) DO UPDATE SET due=1",
            [],
        )?;
    }
    Ok(cleared)
}

/// Puts the page in. With `first`, what [`Worker::make_room`] left of the last version goes before
/// it. `done` is the stamp of a task that is all in with this page.
fn put(
    tx: &Transaction<'_>,
    id: &str,
    page: &Page,
    first: bool,
    done: Option<&str>,
) -> rusqlite::Result<()> {
    if first {
        tx.execute(
            "INSERT INTO history_tasks(task,stamp,closed_ms,profile,project) VALUES(?1,'',?2,?3,?4) ON CONFLICT(task) DO UPDATE SET stamp='',closed_ms=excluded.closed_ms,profile=excluded.profile,project=excluded.project",
            params![id, page.closed_ms, page.profile, page.project],
        )?;
        clear(tx, id)?;
    }
    for text in &page.texts {
        let Place { part, position } = text.place;
        tx.prepare_cached("INSERT INTO history_rows(task,part,position) VALUES(?1,?2,?3)")?
            .execute(params![id, part, position])?;
        let row = tx.last_insert_rowid();
        let (title, body) = if part == TITLE {
            (text.words.as_str(), "")
        } else {
            ("", text.words.as_str())
        };
        tx.prepare_cached("INSERT INTO history_fts(rowid,title,body,grams) VALUES(?1,?2,?3,?4)")?
            .execute(params![row, title, body, text.grams])?;
    }
    if let Some(stamp) = done {
        tx.execute(
            "UPDATE history_tasks SET stamp=?2 WHERE task=?1",
            [id, stamp],
        )?;
    }
    Ok(())
}
