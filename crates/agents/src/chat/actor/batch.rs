//! Give other tasks a turn while decoding queued records, without splitting a write.

use super::{Actor, SAVE};
use devbox_harness::client::Received;
use futures::FutureExt;
use tokio::time::{Duration, Instant};

/// Batch limits also apply when draining a fixed snapshot before a stop.
const BATCH: usize = 256;
const BATCH_BYTES: usize = 1024 * 1024;
/// Check between complete records. A single large line still has to be decoded in full.
const SLICE_BYTES: usize = 128 * 1024;
const SLICE_TIME: Duration = Duration::from_millis(4);

impl Actor {
    /// Takes in what has arrived and stores it, at once unless it is added text alone.
    pub(super) async fn records(&mut self, first: Option<Received>) {
        if let Some(first) = first {
            self.batch(first, BATCH).await;
        } else if self.link.is_some() {
            // The host and the tool stay.
            self.release().await;
            self.again();
        }
    }

    pub(super) async fn batch(&mut self, first: Received, limit: usize) -> usize {
        let (mut bytes, mut count, mut next) = (0, 0, Some(first));
        let (mut from, mut started) = (0, Instant::now());
        while let Some(entry) = next {
            self.rest.told(&entry);
            bytes += entry.body.len();
            count += 1;
            if self.take(entry).is_err() {
                self.panicked().await;
                return count;
            }
            if count >= limit.min(BATCH) || bytes >= BATCH_BYTES {
                break;
            }
            let Some(link) = &mut self.link else { break };
            if bytes - from >= SLICE_BYTES || started.elapsed() >= SLICE_TIME {
                // Yield before taking the next record, and never wait for more input.
                if link.client.queued().unwrap_or_default() == 0 {
                    break;
                }
                tokio::task::yield_now().await;
                from = bytes;
                started = Instant::now();
            }
            next = link.client.next().now_or_never().flatten();
        }
        if let Some(link) = &mut self.link {
            if link.urgent {
                self.commit(true).await;
            } else if link.save_at.is_none() {
                link.save_at = Some(Instant::now() + SAVE);
            }
            self.caught_up().await;
        }
        count
    }
}
