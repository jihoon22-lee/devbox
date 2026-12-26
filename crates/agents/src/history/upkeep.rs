//! What the daemon does about past tasks by itself: at its start, and once an hour.

use super::{HistoryIndex, keep::DAILY_DELETE};
use crate::service::{AgentsService, Result, now_ms};
use devbox_protocol::Internal;
use rusqlite::params;
use std::{sync::Arc, time::Duration};

/// The start of the daemon has other work.
const FIRST: Duration = Duration::from_secs(5 * 60);
const HOUR: Duration = Duration::from_secs(60 * 60);
/// Between two times that the index is tidied.
const TIDY_MS: i64 = 24 * 60 * 60 * 1000;

impl AgentsService {
    /// Finishes what the last daemon left of its deletions, then does [`Self::hourly`] five
    /// minutes from now and every hour. The daemon calls this once.
    pub fn start_upkeep(self: &Arc<Self>) {
        let svc = self.clone();
        self.background.spawn(async move {
            tokio::select! {
                // The end of the daemon does not wait for either: what is cut off is due again.
                () = svc.stop.cancelled() => {}
                () = svc.upkeep() => {}
            }
        });
    }

    async fn upkeep(&self) {
        self.finish_deletions(None).await;
        let mut wait = FIRST;
        loop {
            tokio::time::sleep(wait).await;
            wait = HOUR;
            if let Err(error) = self.hourly(now_ms()).await {
                tracing::warn!(?error, "upkeep of past tasks failed");
            }
        }
    }

    /// The daemon may end at any `await` in here.
    pub(crate) async fn hourly(&self, now_ms: i64) -> Result<()> {
        // Before the index is tidied, so that the words of these go too.
        let deleted = self.delete_old(now_ms, DAILY_DELETE).await;
        let images = self.remove_unused_images(now_ms).await;
        if let Some(index) = self.history.get() {
            index.tidy(now_ms).await?;
        }
        deleted.and(images)
    }
}

impl HistoryIndex {
    /// Merges the search table into one part, which leaves the words of deleted tasks out. Only
    /// when some were deleted since the last time and that was a day ago: it rewrites all of it.
    async fn tidy(&self, now_ms: i64) -> Result<()> {
        let tidied = self.db.write(move |tx| {
            // A time to come is of a clock that was set back since.
            let due: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM history_upkeep WHERE due=1 AND (?1-ran_ms>=?2 OR ran_ms>?1))",
                params![now_ms, TIDY_MS],
                |row| row.get(0),
            )?;
            if due {
                tx.execute("INSERT INTO history_fts(history_fts) VALUES('optimize')", [])?;
                tx.execute("UPDATE history_upkeep SET due=0,ran_ms=?1", [now_ms])?;
            }
            Ok(())
        });
        tidied.await.internal("tidy the index of past tasks")
    }
}
