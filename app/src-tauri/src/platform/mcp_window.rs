//! One opt-in native host per application. Tauri is only the control plane:
//! the session's HWND, COM controllers and callbacks all live on their own STA.
use crate::core::mcp_window::{WindowAction, allowed};
use serde::Serialize;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
    time::Duration,
};
use tauri::{AppHandle, Manager, State, WebviewWindow, ipc::Channel};
use tokio::sync::{oneshot, watch};

mod browser;
mod events;
mod native;
mod profile;

const CLOSED: &str = "격리 화면이 닫혔거나 다른 회차입니다.";
const FAILED: &str = "격리 화면을 준비하지 못했습니다.";
const WAIT: Duration = Duration::from_secs(10);

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum WindowEvent {
    Message { sequence: u32, json: String },
    Cleanup { stopped: bool, removed: bool },
    Failed,
    Closed,
}

struct Command {
    action: WindowAction,
    done: oneshot::Sender<()>,
}

struct Active {
    key: String,
    main: usize,
    stop: Arc<AtomicBool>,
    sender: SyncSender<Command>,
    closed: watch::Sender<bool>,
}

#[derive(Default)]
struct Registry {
    quitting: bool,
    active: Option<Active>,
    // Close releases the visible slot before its browser releases file locks.
    cleanup: Vec<watch::Receiver<Option<profile::Cleanup>>>,
}

#[derive(Clone, Default)]
pub struct Windows(Arc<Mutex<Registry>>);

impl Windows {
    fn release(&self, stop: &Arc<AtomicBool>) {
        if let Ok(mut state) = self.0.lock()
            && state
                .active
                .as_ref()
                .is_some_and(|open| Arc::ptr_eq(&open.stop, stop))
        {
            state.active = None;
        }
    }
}

fn caller(window: &WebviewWindow) -> Result<usize, String> {
    if window.label() != "main" {
        return Err(CLOSED.into());
    }
    window
        .hwnd()
        .map(|value| value.0 as usize)
        .map_err(|_| CLOSED.into())
}

#[tauri::command]
pub async fn mcp_window_open(
    window: WebviewWindow,
    key: String,
    sink: Channel<WindowEvent>,
    state: State<'_, Windows>,
) -> Result<(), String> {
    let main = caller(&window)?;
    if !allowed(window.label(), main, main, &key, &key) {
        return Err(CLOSED.into());
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (sender, receiver) = mpsc::sync_channel(8);
    let (closed, _) = watch::channel(false);
    let (cleaned, completion) = watch::channel(None);
    {
        // Hold the quit gate through registration. Either this round sees
        // the new session and closes it, or the new session cannot start.
        let gate = window.app_handle().state::<super::quit::QuitState>();
        let quit = gate.state.lock().map_err(|_| FAILED.to_owned())?;
        let mut registry = state.inner().0.lock().map_err(|_| FAILED.to_owned())?;
        if !quit.can_show_capture()
            || registry.quitting
            || registry.active.is_some()
            || !native::main_visible(main)
        {
            return Err("이미 격리 화면이 열려 있거나 앱이 종료 중입니다.".into());
        }
        registry
            .cleanup
            .retain(|receipt| receipt.has_changed().is_ok() && receipt.borrow().is_none());
        registry.cleanup.push(completion);
        registry.active = Some(Active {
            key,
            main,
            stop: stop.clone(),
            sender,
            closed: closed.clone(),
        });
    }
    let windows = state.inner().clone();
    let worker_stop = stop.clone();
    let thread = std::thread::Builder::new()
        .name("devbox-mcp-view".into())
        .spawn(move || {
            let mut profile = profile::Profile::default();
            let result = catch_unwind(AssertUnwindSafe(|| {
                native::run(main, &worker_stop, receiver, sink.clone(), &mut profile)
            }));
            let canceled = worker_stop.swap(true, Ordering::AcqRel);
            windows.release(&worker_stop);
            closed.send_replace(true);
            let terminal = if canceled || matches!(result, Ok(Ok(()))) {
                WindowEvent::Closed
            } else {
                WindowEvent::Failed
            };
            let _ = sink.send(terminal);
            // Browser file locks can outlive Close. Drop and retry only this
            // particular session's directory, off the main window thread.
            let result = profile.cleanup();
            cleaned.send_replace(Some(result));
            let _ = sink.send(WindowEvent::Cleanup {
                stopped: result.stopped,
                removed: result.removed,
            });
        });
    if thread.is_err() {
        state.release(&stop);
        return Err(FAILED.into());
    }
    Ok(())
}

#[tauri::command]
pub async fn mcp_window_action(
    window: WebviewWindow,
    key: String,
    action: WindowAction,
    state: State<'_, Windows>,
) -> Result<(), String> {
    let owner = caller(&window)?;
    if !action.valid() {
        return Err("격리 화면 요청이 올바르지 않습니다.".into());
    }
    let (sender, stop, mut closed) = {
        let registry = state.inner().0.lock().map_err(|_| CLOSED.to_owned())?;
        let Some(active) = &registry.active else {
            return Err(CLOSED.into());
        };
        if !allowed(window.label(), active.main, owner, &active.key, &key) {
            return Err(CLOSED.into());
        }
        (
            active.sender.clone(),
            active.stop.clone(),
            active.closed.subscribe(),
        )
    };
    // A close bypasses a full queue. An acknowledgement for hide or resize
    // means the STA applied it, not just that this command queued it.
    if matches!(action, WindowAction::Close {}) {
        stop.store(true, Ordering::Release);
        return match tokio::time::timeout(WAIT, closed.wait_for(|done| *done)).await {
            Ok(Ok(_)) => Ok(()),
            _ => Err(CLOSED.into()),
        };
    }
    if stop.load(Ordering::Acquire) {
        return Err(CLOSED.into());
    }
    let (done, rx) = oneshot::channel();
    if sender.try_send(Command { action, done }).is_err() {
        stop.store(true, Ordering::Release);
        return Err(CLOSED.into());
    }
    match tokio::time::timeout(WAIT, rx).await {
        Ok(Ok(())) => Ok(()),
        // A lost ACK means the STA is ending. Do not turn its failure into
        // a requested closure by overwriting its reason on this thread.
        Ok(Err(_)) => Err(FAILED.into()),
        Err(_) => {
            stop.store(true, Ordering::Release);
            Err(FAILED.into())
        }
    }
}

impl Registry {
    fn stop(&mut self, permanent: bool) -> Vec<watch::Receiver<Option<profile::Cleanup>>> {
        self.quitting |= permanent;
        if let Some(active) = &self.active {
            active.stop.store(true, Ordering::Release);
        }
        self.cleanup.clone()
    }
}

fn stop(app: &AppHandle, permanent: bool) -> Vec<watch::Receiver<Option<profile::Cleanup>>> {
    let Some(windows) = app.try_state::<Windows>() else {
        return Vec::new();
    };
    let Ok(mut state) = windows.inner().0.lock() else {
        return Vec::new();
    };
    state.stop(permanent)
}

/// Idempotent on main-window destruction and on application exit.
pub fn shutdown(app: &AppHandle) {
    drop(stop(app, true));
}

/// A tray hide ends this session, without disabling the next one.
pub fn hide_main(app: &AppHandle) {
    drop(stop(app, false));
}

/// A quit or update round can still be declined. Its quit gate prevents new
/// registrations while one deadline covers every outstanding profile.
pub async fn shutdown_and_wait(app: &AppHandle) -> bool {
    let receipts = stop(app, false);
    tokio::time::timeout(Duration::from_millis(4500), async move {
        let mut complete = true;
        for mut receipt in receipts {
            let status = receipt.wait_for(Option::is_some).await;
            complete &= status.is_ok_and(|result| result.is_some_and(|c| c.removed && c.stopped));
        }
        complete
    })
    .await
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temporary_close_preserves_pending_cleanup_and_does_not_seal_the_registry() {
        let (cleaned, receipt) = watch::channel(None);
        let (sender, _) = mpsc::sync_channel(1);
        let (closed, _) = watch::channel(false);
        let stop = Arc::new(AtomicBool::new(false));
        let mut registry = Registry {
            active: Some(Active {
                main: 1,
                key: "test".into(),
                stop: stop.clone(),
                sender,
                closed,
            }),
            cleanup: vec![receipt],
            ..Default::default()
        };
        let receipts = registry.stop(false);
        assert!(!registry.quitting && stop.load(Ordering::Acquire));
        registry.active = None;
        assert!(receipts[0].borrow().is_none());
        let still_pending = registry.stop(false);
        cleaned.send_replace(Some(profile::Cleanup {
            stopped: true,
            removed: false,
        }));
        assert!(still_pending[0].borrow().is_some_and(|c| !c.removed));
        drop(registry.stop(true));
        drop(registry.stop(false));
        assert!(registry.quitting);
    }

    #[test]
    fn stale_worker_cannot_release_another_sessions_window() {
        let windows = Windows::default();
        let (sender, _) = mpsc::sync_channel(1);
        let (closed, _) = watch::channel(false);
        let stop = Arc::new(AtomicBool::new(false));
        windows.0.lock().expect("state").active = Some(Active {
            main: 1,
            key: "test".into(),
            stop: stop.clone(),
            sender,
            closed,
        });
        windows.release(&Arc::new(AtomicBool::new(true)));
        assert!(windows.0.lock().expect("state").active.is_some());
        windows.release(&stop);
        assert!(windows.0.lock().expect("state").active.is_none());
    }
}
