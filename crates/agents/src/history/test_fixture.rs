//! Closed tasks in databases of their own, and the index over them.

use super::{index::HistoryIndex, query, *};
use crate::{
    AgentTask, AgentsChanged, AgentsChangedTopic,
    chat::{
        model::{ChatRecord, StoredItem},
        store::{self as chats, ChatRow},
        test_fixture::{Fixture, item, task},
    },
    state::AgentState,
    store,
};
use devbox_core::{Db, Hub};
use devbox_harness::model::ChatItemBody;
use rusqlite::params;
use std::{future::Future, path::PathBuf, time::Duration};
use tokio::sync::watch;

/// Stops the index between the reading and the writing of a batch. It starts open.
#[derive(Clone)]
pub(super) struct Hold {
    reached: watch::Sender<usize>,
    allowed: watch::Sender<usize>,
}
impl Default for Hold {
    fn default() -> Self {
        Self {
            reached: watch::Sender::new(0),
            allowed: watch::Sender::new(usize::MAX),
        }
    }
}
impl Hold {
    pub async fn batch(&self) {
        self.reached.send_modify(|count| *count += 1);
        let count = self.count();
        let mut allowed = self.allowed.subscribe();
        let _ = allowed.wait_for(|allowed| count <= *allowed).await;
    }

    /// The batches so far, a held one too.
    pub fn count(&self) -> usize {
        *self.reached.borrow()
    }

    /// Lets this many more through and holds the one behind them.
    pub fn after(&self, batches: usize) {
        self.allowed.send_replace(self.count() + batches);
    }

    pub async fn held(&self) {
        let allowed = *self.allowed.borrow();
        let mut reached = self.reached.subscribe();
        let held = reached.wait_for(|count| *count > allowed);
        soon(held).await.expect("the index is there");
    }

    pub fn open(&self) {
        self.allowed.send_replace(usize::MAX);
    }
}

pub(super) async fn soon<T>(what: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(30), what)
        .await
        .expect("it takes too long")
}

/// Lets `time` pass on the clock of the timers, and a little on the real one.
pub(super) async fn pass(time: Duration) {
    tokio::time::pause();
    tokio::time::advance(time).await;
    tokio::time::resume();
    tokio::time::sleep(Duration::from_millis(20)).await;
}

pub(super) struct Past {
    pub root: tempfile::TempDir,
    pub db: Db,
    pub hub: Hub,
    index: Option<HistoryIndex>,
}

impl Past {
    pub fn new() -> Self {
        Self::over(tempfile::tempdir().expect("owned folder"))
    }

    pub fn over(root: tempfile::TempDir) -> Self {
        let db = open(&root, crate::MIGRATIONS);
        Self {
            root,
            db,
            hub: Hub::new(),
            index: None,
        }
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    /// The daemon starts. Its index has not run yet when this returns.
    pub fn start(&mut self) -> Hold {
        let index = IndexDb::open(&self.file("index.db")).expect("index");
        let index = HistoryIndex::start(self.db.clone(), index, &self.hub, false).expect("start");
        self.index.insert(index).hold.clone()
    }

    /// The daemon is killed, as far as the index goes.
    pub async fn kill(&mut self) {
        self.index = None;
        // Its connections close a little later, and the last one removes the log beside the file
        // by its name. That must not be the log of the next index.
        let file = self.file("index.db").to_string_lossy().into_owned();
        let open = || {
            let mut files = std::fs::read_dir("/proc/self/fd").expect("open files");
            files.any(|open| {
                let to = open.and_then(|open| std::fs::read_link(open.path()));
                to.is_ok_and(|to| to.to_string_lossy().starts_with(&file))
            })
        };
        soon(async {
            tokio::task::yield_now().await;
            while open() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
    }

    pub fn index(&self) -> &HistoryIndex {
        self.index.as_ref().expect("started")
    }

    pub async fn filled(&self) {
        filled(self.index()).await;
    }

    pub fn told(&self, id: &str) {
        let changed = AgentsChanged {
            rev: "1".into(),
            id: id.into(),
        };
        self.hub.publish::<AgentsChangedTopic>(1, &changed);
    }

    pub async fn read(&self, p: GetHistory) -> HistoryPage {
        query::read(&self.db, self.index.as_ref(), p)
            .await
            .expect("history")
    }

    pub async fn find(&self, text: &str) -> HistoryPage {
        self.read(words(text)).await
    }

    /// The found task, which has to be the only one.
    pub async fn only(&self, text: &str) -> HistoryEntry {
        let mut page = self.find(text).await;
        assert_eq!(page.items.len(), 1, "{text}: {:?}", page.items);
        page.items.remove(0)
    }

    /// The rows of the index: all of a task, and those of texts that are there once.
    pub async fn rows(&self, id: &str) -> (i64, i64) {
        let id = id.to_owned();
        let count = "SELECT count(*),count(DISTINCT part*1000000+position) FROM history_rows r
  JOIN history_fts f ON f.rowid=r.id WHERE task=?1";
        let index = &self.index().db;
        index
            .read(move |tx| tx.query_row(count, [id], |row| Ok((row.get(0)?, row.get(1)?))))
            .await
            .expect("rows")
    }

    pub async fn count(&self, sql: &'static str) -> i64 {
        let index = &self.index().db;
        index
            .read(move |tx| tx.query_row(sql, [], |row| row.get(0)))
            .await
            .expect("count")
    }

    /// What deleting a record does to `devbox.db`.
    pub async fn remove(&self, id: &str) {
        let id = id.to_owned();
        self.db
            .write(move |tx| {
                tx.execute("DELETE FROM agents_items WHERE chat=?1", [&id])?;
                tx.execute("DELETE FROM agents_chats WHERE id=?1", [&id])?;
                tx.execute("DELETE FROM agents_tasks WHERE id=?1", [&id])
            })
            .await
            .expect("remove");
    }
}

pub(super) fn open(root: &tempfile::TempDir, migrations: &[devbox_core::Migration]) -> Db {
    let root = root.path();
    Db::open(
        &root.join("devbox.db"),
        &root.join("backups"),
        "test",
        migrations,
    )
    .expect("db")
}

/// A whole service with its index.
pub(super) async fn service() -> Fixture {
    let f = Fixture::new();
    let index = IndexDb::open(&f.svc.paths.index_db_path).expect("index");
    f.svc.start_history(index).expect("start");
    filled(f.svc.history.get().expect("index")).await;
    f
}

pub(super) async fn filled(index: &HistoryIndex) {
    soon(async {
        while index.filling() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
}

pub(super) fn words(text: &str) -> GetHistory {
    GetHistory {
        text: text.into(),
        ..Default::default()
    }
}

/// A closed conversation. [`put`] stores it.
pub(super) fn closed(id: &str, title: &str, closed_ms: i64) -> AgentTask {
    let mut task = task(id, "chat", AgentState::Closed);
    task.title = title.into();
    task.closed_ms = Some(closed_ms);
    task.closed_how = Some(CloseHow::Ended);
    task
}

/// The same of a command-line tool.
pub(super) fn terminal(id: &str, title: &str, closed_ms: i64) -> AgentTask {
    let mut task = closed(id, title, closed_ms);
    task.mode = AgentMode::Cli;
    task
}

pub(super) fn user(text: &str) -> StoredItem {
    item(ChatItemBody::User {
        text: text.into(),
        instruction: None,
        images: vec![],
    })
}

/// Stores a task, with a conversation unless `items` is `None`. Nobody is told.
pub(super) async fn put(db: &Db, task: AgentTask, items: Option<Vec<StoredItem>>) {
    db.write(move |tx| {
        store::put(tx, &task)?;
        let Some(items) = items else {
            return Ok(());
        };
        let mut chat = ChatRow {
            id: task.id,
            generation: 1,
            applied_seq: 0,
            change: 0,
            record: ChatRecord::default(),
            adapter: None,
        };
        chats::insert(tx, &chat)?;
        for (at, item) in items.iter().enumerate() {
            chats::put_item(tx, &mut chat, &format!("k{at}"), false, item)?;
        }
        tx.execute(
            "UPDATE agents_chats SET change=?2 WHERE id=?1",
            params![chat.id, chat.change as i64],
        )?;
        Ok(())
    })
    .await
    .expect("put");
}

pub(super) fn ids(page: &HistoryPage) -> Vec<&str> {
    page.items.iter().map(|item| item.id.as_str()).collect()
}

/// The parts of the text that its ranges mark.
pub(super) fn marked(found: &HistoryFound) -> Vec<String> {
    let units: Vec<u16> = found.text.encode_utf16().collect();
    let of = |(from, to): &(u32, u32)| {
        String::from_utf16(&units[*from as usize..*to as usize]).expect("whole characters")
    };
    found.ranges.iter().map(of).collect()
}
