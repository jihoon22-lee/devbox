//! 송신 기록: 파일이 원본이고 `index.db`의 `api_history`는 다시 만들 수 있는 색인이다.
//! 시작 때와 24시간마다 30일 넘은 날짜 폴더·행을 지운다.
mod files;
mod index;
mod proof;
pub(crate) use files::day;
pub(crate) use proof::Receipt;
pub(crate) mod sanitize;

use crate::service::Clock;
use crate::validate::too_large;
use crate::{ApiError, HistoryEntry, HistoryId, HistoryPage, HistoryQuery, R};
use devbox_core::IndexDb;
use devbox_protocol::Internal;
use std::path::PathBuf;

pub const API_INDEX_VERSION: u32 = 2;
pub(crate) const RETENTION_DAYS: i64 = 30;
const MAX_PAGE_BYTES: usize = 768 * 1024;

pub(crate) struct History {
    root: PathBuf,
    index: IndexDb,
    clock: Clock,
    #[cfg(test)]
    peak_replay_entries: std::sync::atomic::AtomicUsize,
}

fn cursor(text: &str) -> Result<(i64, String), ApiError> {
    let (sent, id) = text
        .split_once(':')
        .ok_or_else(|| ApiError::input("before", "cursor"))?;
    let sent = sent
        .parse()
        .map_err(|_| ApiError::input("before", "cursor"))?;
    if !files::valid_id(id) {
        return Err(ApiError::input("before", "cursor"));
    }
    Ok((sent, id.to_owned()))
}

impl History {
    /// Refill after a schema change or an interrupted scan.
    pub(crate) fn open(
        root: PathBuf,
        index: IndexDb,
        clock: Clock,
    ) -> Result<(Self, bool), devbox_core::CoreError> {
        let rebuild =
            index.ensure_domain_with_replay("api", API_INDEX_VERSION, index::SQL, |tx| {
                tx.query_row("SELECT EXISTS(SELECT 1 FROM api_replay)", [], |r| r.get(0))
            })?;
        Ok((
            Self {
                root,
                index,
                clock,
                #[cfg(test)]
                peak_replay_entries: Default::default(),
            },
            rebuild,
        ))
    }

    pub(crate) fn now(&self) -> i64 {
        (self.clock)()
    }

    pub(crate) async fn record(
        &self,
        entry: HistoryEntry,
        body: Vec<u8>,
    ) -> std::io::Result<Receipt> {
        let root = self.root.clone();
        let row = index::Row::from(&entry);
        let receipt = tokio::task::spawn_blocking(move || files::write(&root, entry, &body))
            .await
            .map_err(std::io::Error::other)??;
        self.index
            .write(move |tx| index::insert(tx, &row))
            .await
            .map_err(std::io::Error::other)?;
        Ok(receipt)
    }

    pub(crate) async fn page(&self, q: HistoryQuery) -> R<HistoryPage> {
        if !(1..=256).contains(&q.limit) {
            return Err(ApiError::input("limit", "range").into());
        }
        let before = q.before.as_deref().map(cursor).transpose()?;
        let origin = index::origin_key(&q.origin);
        let limit = q.limit;
        let mut rows = self
            .index
            .read(move |tx| index::page(tx, before, origin, limit))
            .await
            .internal("read api history")?;
        let mut more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        let mut size = 64;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            size += serde_json::to_vec(&row)
                .map(|b| b.len() + 1)
                .unwrap_or(MAX_PAGE_BYTES);
            if size > MAX_PAGE_BYTES {
                more = true;
                break;
            }
            items.push(row);
        }
        if items.is_empty() && more {
            return Err(too_large(MAX_PAGE_BYTES).into());
        }
        let next = more
            .then(|| items.last().map(|i| format!("{}:{}", i.sent_at_ms, i.id)))
            .flatten();
        Ok(HistoryPage { items, next })
    }

    pub(crate) async fn get(&self, q: HistoryId) -> R<HistoryEntry> {
        if !files::valid_id(&q.id) {
            return Err(ApiError::HistoryNotFound.into());
        }
        let id = q.id.clone();
        let day = self
            .index
            .read(move |tx| index::day_of(tx, &id))
            .await
            .internal("read api history")?
            .ok_or(ApiError::HistoryNotFound)?;
        let root = self.root.clone();
        tokio::task::spawn_blocking(move || files::read(&root, &day, &q.id))
            .await
            .internal("read api history")?
            .map_err(|_| ApiError::HistoryNotFound.into())
    }

    /// Only the receipt created after this daemon's successful durable write admits export.
    pub(crate) async fn export_get(&self, receipt: Receipt) -> std::io::Result<HistoryEntry> {
        let root = self.root.clone();
        tokio::task::spawn_blocking(move || proof::read(&root, &receipt))
            .await
            .map_err(std::io::Error::other)?
    }

    /// 30일 넘은 행과 날짜 폴더를 지운다.
    pub(crate) async fn prune(&self) -> Result<(), devbox_core::CoreError> {
        let cutoff = self.now() - RETENTION_DAYS * files::DAY_MS;
        self.index.write(move |tx| index::prune(tx, cutoff)).await?;
        let root = self.root.clone();
        let day = files::day(cutoff);
        let _ = tokio::task::spawn_blocking(move || files::prune(&root, &day)).await;
        Ok(())
    }

    /// 기록 파일을 다시 읽어 색인을 채운다(완료 전 `api.history`는 있는 행만 보여 준다).
    pub(crate) async fn rebuild(&self) -> Result<(), devbox_core::CoreError> {
        let root = self.root.clone();
        let mut scan = tokio::task::spawn_blocking(move || files::scan(root))
            .await
            .map_err(|_| devbox_core::CoreError::DbClosed)?
            .map_err(devbox_core::io_err("list API history"))?;
        let mut failure = None;
        loop {
            // Wait for the writer before reading the next batch.
            let (rest, entries, error) = tokio::task::spawn_blocking(move || {
                let entries = scan
                    .by_ref()
                    .filter_map(|row| match row {
                        Ok(row) => Some(row),
                        Err(error) => {
                            failure = Some(error);
                            None
                        }
                    })
                    .take(256)
                    .collect::<Vec<_>>();
                (scan, entries, failure)
            })
            .await
            .map_err(|_| devbox_core::CoreError::DbClosed)?;
            scan = rest;
            failure = error;
            if entries.is_empty() {
                break;
            }
            #[cfg(test)]
            self.peak_replay_entries
                .fetch_max(entries.len(), std::sync::atomic::Ordering::Relaxed);
            self.index
                .write(move |tx| {
                    for entry in &entries {
                        index::insert(tx, entry)?;
                    }
                    Ok(())
                })
                .await?;
        }
        if let Some(error) = failure {
            return Err(devbox_core::io_err("read API history")(error));
        }
        self.index
            .write(|tx| tx.execute_batch("DELETE FROM api_replay"))
            .await
    }
}

#[tokio::test]
async fn interrupted_history_replay_restarts_after_a_committed_chunk()
-> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("index.db");
    let open = || {
        History::open(
            root.path().into(),
            IndexDb::open(&path)?,
            std::sync::Arc::new(|| 0),
        )
    };
    let (history, _) = open()?;
    std::fs::create_dir(root.path().join(day(0)))?;
    for i in 0..257 {
        let entry = HistoryEntry {
            id: format!("{i:032x}"),
            sent_at_ms: 0,
            method: "GET".into(),
            url: format!("https://example.test/{i}"),
            snapshot: crate::template_tests::snapshot(),
            tls_verify: true,
            run_id: None,
            origin: None,
            outcome: crate::HistoryOutcome::Ok,
            error: None,
            response: Some(crate::HistoryResponse {
                status: 200,
                reason: "OK".into(),
                http_version: "HTTP/1.1".into(),
                headers: vec![],
                redirects: vec![],
                elapsed_ms: i,
                size_bytes: 6144,
                binary: false,
            }),
            body_base64: "YWJj".repeat(2048),
            body_truncated: false,
        };
        std::fs::write(
            files::entry_path(root.path(), &day(0), &entry.id),
            serde_json::to_vec(&entry)?,
        )?;
    }
    let count = |tx: &rusqlite::Transaction<'_>| {
        tx.query_row("SELECT count(*) FROM api_history", [], |r| {
            r.get::<_, usize>(0)
        })
    };
    history.index.write(|tx| tx.execute_batch("CREATE TRIGGER stop BEFORE INSERT ON api_history WHEN (SELECT count(*) FROM api_history)=256 BEGIN SELECT RAISE(ABORT, 'stop'); END;")).await?;
    assert!(history.rebuild().await.is_err());
    assert_eq!(history.index.read(count).await?, 256);
    assert_eq!(
        history
            .peak_replay_entries
            .load(std::sync::atomic::Ordering::Relaxed),
        256
    );
    history
        .index
        .write(|tx| tx.execute_batch("DROP TRIGGER stop; DELETE FROM api_history"))
        .await?;
    drop(history);
    // Force a read failure even for privileged test users.
    let id = format!("{:032x}", 0);
    let source = files::entry_path(root.path(), &day(0), &id);
    let saved = root.path().join("saved");
    std::fs::rename(&source, &saved)?;
    std::fs::create_dir(&source)?;
    let (incomplete, pending) = open()?;
    assert!(pending);
    assert!(incomplete.rebuild().await.is_err());
    assert_eq!(incomplete.index.read(count).await?, 256);
    drop(incomplete);
    std::fs::remove_dir(&source)?;
    std::fs::rename(saved, source)?;
    std::fs::write(
        files::entry_path(root.path(), &day(0), &"f".repeat(32)),
        b"{",
    )?;
    let (retry, pending) = open()?;
    assert!(pending);
    retry.rebuild().await?;
    assert_eq!(
        retry
            .get(HistoryId { id: id.clone() })
            .await
            .expect("restored entry")
            .id,
        id
    );
    assert_eq!(retry.index.read(count).await?, 257);
    assert_eq!(
        retry
            .peak_replay_entries
            .load(std::sync::atomic::Ordering::Relaxed),
        256
    );
    let rows = retry
        .index
        .read(|tx| index::page(tx, None, None, 256))
        .await?;
    assert_eq!(rows.len(), 257);
    for (i, row) in (0..257).zip(rows.into_iter().rev()) {
        assert_eq!(row.id, format!("{i:032x}"));
        assert_eq!(row.url, format!("https://example.test/{i}"));
        assert_eq!(
            (row.status, row.elapsed_ms, row.size_bytes),
            (Some(200), i, 6144)
        );
    }
    assert!(!open()?.1);
    Ok(())
}

#[tokio::test]
async fn history_replay_only_treats_a_missing_root_as_empty()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("api-history");
    let index = IndexDb::open(&dir.path().join("index.db"))?;
    let open = || History::open(root.clone(), index.clone(), std::sync::Arc::new(|| 0));
    std::fs::write(&root, "not a directory")?;
    let (history, _) = open()?;
    assert!(history.rebuild().await.is_err());
    assert!(open()?.1);
    std::fs::remove_file(&root)?;
    history.rebuild().await?;
    assert!(!open()?.1);
    Ok(())
}
