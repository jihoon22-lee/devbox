//! From kernel events to batches, and when to look over the whole vault instead.
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::Instant;

pub(super) const BATCH: Duration = Duration::from_millis(300);
const MAX_BATCH_PATHS: usize = 2_048;
/// The longest wait for a burst to end before looking all the same.
const BURST_LIMIT: Duration = Duration::from_secs(10);
/// The pause after a look. It doubles while looks go on, so that whatever keeps asking
/// for them cannot keep the daemon busy.
pub(super) const FIRST_PAUSE: Duration = Duration::from_secs(1);
const MAX_PAUSE: Duration = Duration::from_secs(64);
/// Looks have stopped when none was wanted for this long after a pause ended.
const CALM: Duration = Duration::from_secs(60);

/// The path was removed or moved away.
pub(super) const GONE: u8 = 1;
/// The path was created or moved here.
pub(super) const ARRIVED: u8 = 2;

/// Each path with what happened to it.
pub(super) type Batch = HashMap<PathBuf, u8>;

pub(super) struct Message {
    paths: Vec<PathBuf>,
    how: u8,
}

#[derive(Default)]
pub(super) struct Signals {
    /// The kernel dropped events: new folders may be unwatched.
    kernel: AtomicBool,
    /// Our own channel had no room: events are lost, no watch is.
    cut: AtomicBool,
    /// Every event read from the kernel, to know when it has gone quiet.
    events: AtomicUsize,
}

pub(super) fn forward(
    tx: &mpsc::Sender<Message>,
    signals: &Signals,
    event: notify::Result<notify::Event>,
) {
    use notify::EventKind;
    use notify::event::{ModifyKind, RenameMode};
    let Ok(event) = event else { return };
    signals.events.fetch_add(1, Ordering::SeqCst);
    // Our own hash reads raise open/close-nowrite events; only changes matter.
    if matches!(event.kind, EventKind::Access(_)) {
        return;
    }
    // The kernel's own overflow comes without paths: the empty message wakes the reader.
    if event.need_rescan() {
        signals.kernel.store(true, Ordering::SeqCst);
    }
    let how = match event.kind {
        EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(RenameMode::To)) => ARRIVED,
        EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(RenameMode::From)) => GONE,
        _ => 0,
    };
    let message = Message {
        paths: event.paths,
        how,
    };
    if let Err(mpsc::error::TrySendError::Full(_)) = tx.try_send(message) {
        signals.cut.store(true, Ordering::SeqCst);
    }
}

/// Whether a path had to be left out.
fn extend_capped(batch: &mut Batch, message: Message, cap: usize) -> bool {
    for path in message.paths {
        if batch.len() >= cap && !batch.contains_key(&path) {
            return true;
        }
        *batch.entry(path).or_default() |= message.how;
    }
    false
}

#[derive(Default)]
struct Pace {
    pause: Duration,
    earliest: Option<Instant>,
}

impl Pace {
    /// When a look wanted at `now` may begin.
    fn earliest(&mut self, now: Instant) -> Instant {
        match self.earliest {
            Some(earliest) if now < earliest + CALM => earliest.max(now),
            _ => {
                self.pause = FIRST_PAUSE;
                now
            }
        }
    }
    fn looked(&mut self, now: Instant) {
        self.earliest = Some(now + self.pause);
        self.pause = (self.pause * 2).min(MAX_PAUSE);
    }
}

/// What the loop asks of the watcher. All of it may block.
pub(super) trait Look: Send + Sync + 'static {
    /// Tells what a batch changed; `true` when only reading everything again will do.
    fn check(&self, batch: Batch) -> bool;
    fn watch_again(&self);
    fn look_again(&self);
}

/// Waits until the kernel has had nothing for a batch's time, dropping what comes.
async fn quiet(rx: &mut mpsc::Receiver<Message>, signals: &Signals) {
    let end = Instant::now() + BURST_LIMIT;
    loop {
        let before = signals.events.load(Ordering::SeqCst);
        tokio::time::sleep(BATCH).await;
        while rx.try_recv().is_ok() {}
        if signals.events.load(Ordering::SeqCst) == before || Instant::now() >= end {
            break;
        }
    }
}

pub(super) async fn run<L: Look>(
    mut rx: mpsc::Receiver<Message>,
    signals: Arc<Signals>,
    watch: Weak<L>,
) {
    let mut pace = Pace::default();
    while let Some(first) = rx.recv().await {
        let mut batch = Batch::new();
        let mut cut = extend_capped(&mut batch, first, MAX_BATCH_PATHS);
        let deadline = tokio::time::sleep(BATCH);
        tokio::pin!(deadline);
        while batch.len() < MAX_BATCH_PATHS {
            tokio::select! {
                _ = &mut deadline => break,
                more = rx.recv() => match more {
                    Some(message) => cut |= extend_capped(&mut batch, message, MAX_BATCH_PATHS),
                    None => break,
                },
            }
        }
        let lost =
            cut || signals.cut.load(Ordering::SeqCst) || signals.kernel.load(Ordering::SeqCst);
        if !lost {
            let Some(strong) = watch.upgrade() else { break };
            let check = tokio::task::spawn_blocking(move || strong.check(batch));
            if !check.await.unwrap_or(true) {
                continue;
            }
        }
        // One look covers all that happens until it begins.
        tokio::time::sleep_until(pace.earliest(Instant::now())).await;
        quiet(&mut rx, &signals).await;
        if signals.kernel.load(Ordering::SeqCst) {
            let Some(strong) = watch.upgrade() else { break };
            let _ = tokio::task::spawn_blocking(move || strong.watch_again()).await;
            // Watching again opens every folder, which can overflow by itself. Those
            // events are waited out here, and the reading below covers what they lost.
            quiet(&mut rx, &signals).await;
        }
        signals.kernel.store(false, Ordering::SeqCst);
        signals.cut.store(false, Ordering::SeqCst);
        let Some(strong) = watch.upgrade() else { break };
        let _ = tokio::task::spawn_blocking(move || strong.look_again()).await;
        pace.looked(Instant::now());
    }
}

#[cfg(test)]
#[path = "watch_feed_tests.rs"]
mod tests;
