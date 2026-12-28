//! Ordinary commands have no periodic systemd probe. A wrapper's exit file
//! must therefore be enough to wake us even when its final RPC was lost.
use super::*;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::path::Path;
use tokio::{
    sync::mpsc,
    task::JoinSet,
    time::{Instant, sleep, sleep_until},
};

const FALLBACK: Duration = Duration::from_secs(1);
// Coalesce a burst of renames and give the wrapper's normal notification first turn.
const COALESCE: Duration = Duration::from_millis(35);

fn watch(dir: &Path, wake: &mpsc::Sender<()>) -> notify::Result<RecommendedWatcher> {
    let wake = wake.clone();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.as_ref().ok().is_none_or(|event| {
            event.need_rescan()
                || !event.kind.is_access()
                    && event.paths.iter().any(|path| {
                        path.extension().is_some_and(|ext| ext == "exit")
                            && path
                                .file_stem()
                                .and_then(|id| id.to_str())
                                .is_some_and(|id| exit_record::validate_identity(id).is_ok())
                    })
        }) {
            let _ = wake.try_send(());
        }
    })?;
    watcher.watch(dir, RecursiveMode::NonRecursive)?;
    Ok(watcher)
}

impl RuntimeService {
    pub(super) async fn watch_exits(self: &Arc<Self>, stop: &CancellationToken) {
        let Some(execution) = &self.execution else {
            return;
        };
        let dir = execution.paths.data_dir.join("runs");
        let (wake, mut events) = mpsc::channel(1);
        let mut watcher = None;
        let mut retry = Instant::now();
        loop {
            if stop.is_cancelled() {
                return;
            }
            // The wakeup is needed only if this read finds no live commands.
            // Never accumulate a backlog of old events during active runs.
            let mut changes = self.hub.subscribe("runtime.changed");
            let ids = match self.db.read(run_store::live_command_ids).await {
                Ok(ids) => ids,
                Err(_) => {
                    tracing::warn!("cannot list active commands for exit recovery");
                    tokio::select! {
                        _ = stop.cancelled() => return,
                        _ = sleep(FALLBACK) => continue,
                    }
                }
            };
            if ids.is_empty() {
                watcher = None;
                // No timer and no file watch on an idle daemon. Subscribe before
                // reading the live index so a concurrent first start cannot be lost.
                tokio::select! {
                    _ = stop.cancelled() => return,
                    event = changes.recv() => { if event.is_none() {return;} },
                }
                // The starting row, wrapper report and completed row of a quick
                // command often arrive together. A single lookup after the burst
                // avoids opening a watcher and racing its ordinary exit RPC.
                drop(changes);
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = sleep(COALESCE) => {},
                }
                continue;
            }
            drop(changes);
            if watcher.is_none() && Instant::now() >= retry {
                watcher = watch(&dir, &wake).ok();
                if watcher.is_none() {
                    tracing::warn!("exit file watcher unavailable, checking active commands");
                    retry = Instant::now() + crate::watch::WATCHER_RETRY;
                }
            }
            let deadline = Instant::now() + FALLBACK;
            // A unit without a file is never queried. The watcher is only a
            // hint: paths and run IDs always come from the partial live index.
            let root = dir.clone();
            let scanning = stop.clone();
            let found = tokio::task::spawn_blocking(move || {
                ids.into_iter()
                    .take_while(|_| !scanning.is_cancelled())
                    .filter(|id| {
                        exit_record::validate_identity(id).is_ok()
                            && root.join(format!("{id}.exit")).is_file()
                    })
                    .collect::<Vec<_>>()
            })
            .await;
            if let Ok(ready) = found {
                let mut running = JoinSet::new();
                for id in ready {
                    if running.len() >= 2 {
                        running.join_next().await;
                    }
                    if stop.is_cancelled() {
                        break;
                    }
                    let service = self.clone();
                    running.spawn(async move {
                        if service.recorded_exit(&id, None).await.is_err() {
                            tracing::warn!("command exit recovery failed");
                        }
                    });
                }
                while running.join_next().await.is_some() {}
            }
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = sleep_until(deadline) => {},
                Some(()) = events.recv() => sleep(COALESCE).await,
            }
        }
    }

    pub(super) async fn recorded_exit(&self, id: &str, notified: Option<&str>) -> R<()> {
        let target = {
            // A busy command must not delay the rest of the watcher pass.
            // An RPC can wait. Both recheck the file and row under the lock.
            let _guard = match notified {
                Some(_) => self.run_lock(id).await,
                None => {
                    let Ok(guard) = self.run_gate(id).try_lock_owned() else {
                        return Ok(());
                    };
                    guard
                }
            };
            let store = ExitStore::new(&self.execution()?.paths.data_dir.join("runs"), id)
                .internal("resolve execution result")?;
            let Some(current) = store.current_attempt().internal("read execution attempt")? else {
                return Ok(());
            };
            if notified.is_some_and(|attempt| attempt != current)
                || store
                    .current_exit(Some(&current))
                    .internal("read execution exit")?
                    .is_none()
            {
                return Ok(());
            }
            let value = self.stored(id).await?;
            if notified.is_none()
                && (!value.run.state.is_live() || value.run.kind == RunKind::Service)
            {
                return Ok(());
            }
            if other_invocation(&value.run, &current) {
                return Ok(());
            }
            // Preserve the normal systemd, scheduling, notification and database
            // commit rules. Never submit a command in a recovery path.
            let target = value
                .windows
                .as_ref()
                .and_then(|w| w.copy.as_ref())
                .map(|copy| copy.key.clone());
            self.observe_value(value, false, None).await?;
            target
        };
        if let Some(key) = target {
            self.reconcile_windows_target(&key).await?;
        }
        Ok(())
    }
}
