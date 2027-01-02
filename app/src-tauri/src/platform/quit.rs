use crate::core::{
    connection::IpcError,
    quit::{CAPTURE, CaptureDraft, Quit, Status, note_window},
};
use std::{sync::Mutex, time::Duration};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use tokio::sync::Notify;

#[derive(Default)]
pub struct QuitState {
    pub(crate) state: Mutex<Quit>,
    pub(super) changed: Notify,
}
pub(crate) fn labels(app: &AppHandle) -> Vec<String> {
    app.webview_windows()
        .into_keys()
        .filter(|label| note_window(label) || label == CAPTURE)
        .collect()
}
pub fn approved(app: &AppHandle) -> bool {
    app.state::<QuitState>()
        .state
        .lock()
        .expect("quit state")
        .approved
}
pub fn destroyed(app: &AppHandle, label: &str) {
    let state = app.state::<QuitState>();
    state.state.lock().expect("quit state").invalidate(label);
    state.changed.notify_one();
}
#[tauri::command]
pub fn quit_window_ready(
    window: WebviewWindow,
    state: State<'_, QuitState>,
) -> Result<u64, IpcError> {
    if !note_window(window.label()) && window.label() != CAPTURE {
        return Err(IpcError::new("종료 준비에 참여하는 창이 아닙니다"));
    }
    let lease = state
        .state
        .lock()
        .expect("quit state")
        .register(window.label());
    state.changed.notify_one();
    if lease == 0 {
        return Err(IpcError::new("앱 종료를 준비하고 있습니다"));
    }
    Ok(lease)
}
#[tauri::command]
pub fn quit_window_not_ready(window: WebviewWindow, state: State<'_, QuitState>, lease: u64) {
    state
        .state
        .lock()
        .expect("quit state")
        .unregister(window.label(), lease);
    state.changed.notify_one();
}
#[tauri::command]
pub fn quit_prepared(
    window: WebviewWindow,
    state: State<'_, QuitState>,
    lease: u64,
    round: u64,
    safe: bool,
    capture: Option<CaptureDraft>,
) -> bool {
    let mut quit = state.state.lock().expect("quit state");
    let accepted = if window.label() == CAPTURE {
        capture.is_some_and(|draft| draft.lease == lease && quit.ack_capture(round, draft, safe))
    } else {
        quit.ack(window.label(), lease, round, safe);
        true
    };
    state.changed.notify_one();
    accepted
}
#[tauri::command]
pub async fn quit_app(
    app: AppHandle,
    window: WebviewWindow,
    capture: CaptureDraft,
) -> Result<(), IpcError> {
    super::preferences::main_only(&window)?;
    let state = app.state::<QuitState>();
    let round = state
        .state
        .lock()
        .expect("quit state")
        .start_confirmed(labels(&app), capture)
        .ok_or_else(|| IpcError::new("빠른 캡처와 문서 창을 확인하고 다시 시도하세요"))?;
    let cancel = tokio_util::sync::CancellationToken::new();
    if let Err(error) = prepare_capture(&app, round, &cancel).await {
        abort(&app, round);
        return Err(error);
    }
    if let Err(error) = prepare_round(&app, round, &cancel).await {
        abort(&app, round);
        return Err(error);
    }
    // Creation/destruction of native windows also runs on the UI thread. Recheck and
    // authorize exit in one UI turn, so a newly created WebView cannot slip past the ACK set.
    let (tx, rx) = tokio::sync::oneshot::channel();
    let commit_app = app.clone();
    let scheduled = app.run_on_main_thread(move || {
        let state = commit_app.state::<QuitState>();
        let approved = {
            let mut quit = state.state.lock().expect("quit state");
            if quit.seal(round, &labels(&commit_app)) {
                true
            } else {
                quit.finish(round, false);
                false
            }
        };
        if approved {
            commit_app.exit(0);
        } else {
            resume_documents(&commit_app, round);
        }
        let _ = tx.send(approved);
    });
    if scheduled.is_err() {
        state.state.lock().expect("quit state").finish(round, false);
        resume_documents(&app, round);
        return Err(IpcError::new("종료를 준비하지 못했습니다"));
    }
    if rx.await.unwrap_or(false) {
        Ok(())
    } else {
        Err(IpcError::new(
            "문서를 안전하게 저장하지 못해 종료를 취소했습니다",
        ))
    }
}

/// The real renderer must freeze the approved input before any prompts or runner preparation.
pub(crate) async fn prepare_capture(
    app: &AppHandle,
    round: u64,
    cancel: &tokio_util::sync::CancellationToken,
) -> Result<(), IpcError> {
    prepare_windows(app, round, cancel, true).await
}
pub(crate) async fn prepare_round(
    app: &AppHandle,
    round: u64,
    cancel: &tokio_util::sync::CancellationToken,
) -> Result<(), IpcError> {
    prepare_windows(app, round, cancel, false).await?;
    // Both a normal exit and the update path use this final preparation.
    if !super::mcp_window::shutdown_and_wait(app).await {
        eprintln!("MCP view shutdown or profile removal could not be confirmed");
    }
    Ok(())
}
async fn prepare_windows(
    app: &AppHandle,
    round: u64,
    cancel: &tokio_util::sync::CancellationToken,
    capture_only: bool,
) -> Result<(), IpcError> {
    let state = app.state::<QuitState>();
    let result = async {
        for label in labels(app)
            .into_iter()
            .filter(|label| (label == CAPTURE) == capture_only)
        {
            app.emit_to(&label, "devbox://prepare-quit", round)
                .map_err(|_| IpcError::new("문서 창에 저장을 요청하지 못했습니다"))?;
        }
        loop {
            let status = {
                let quit = state.state.lock().expect("quit state");
                let status = quit.status(round, &labels(app));
                if capture_only && status == Status::Waiting && quit.capture_ready(round) {
                    return Ok(());
                }
                status
            };
            match status {
                Status::Ready => return Ok(()),
                Status::Failed => {
                    return Err(IpcError::new("문서를 저장하지 못해 종료를 취소했습니다"));
                }
                Status::Waiting => state.changed.notified().await,
            }
        }
    };
    let safe = tokio::select! {
        _ = cancel.cancelled() => false,
        result = tokio::time::timeout(Duration::from_secs(30), result) => matches!(result, Ok(Ok(()))),
    };
    if safe {
        Ok(())
    } else if capture_only {
        Err(IpcError::new(
            "빠른 캡처를 확인하지 못해 종료를 취소했습니다",
        ))
    } else {
        Err(IpcError::new(
            "문서를 안전하게 저장하지 못해 종료를 취소했습니다",
        ))
    }
}
pub(crate) fn abort(app: &AppHandle, round: u64) {
    app.state::<QuitState>()
        .state
        .lock()
        .expect("quit state")
        .unseal(round);
    resume_documents(app, round);
}
pub(crate) fn resume_documents(app: &AppHandle, round: u64) {
    for label in labels(app) {
        let _ = app.emit_to(&label, "devbox://cancel-quit", round);
    }
}
pub(crate) fn window_admission<T>(
    app: &AppHandle,
    create: impl FnOnce() -> tauri::Result<T>,
) -> tauri::Result<T> {
    admit(app, Quit::reserve_window, create)
}
pub(crate) fn capture_admission<T>(
    app: &AppHandle,
    create: impl FnOnce() -> tauri::Result<T>,
) -> tauri::Result<T> {
    admit(app, Quit::reserve_capture, create)
}
fn admit<T>(
    app: &AppHandle,
    reserve: fn(&mut Quit) -> bool,
    create: impl FnOnce() -> tauri::Result<T>,
) -> tauri::Result<T> {
    let state = app.state::<QuitState>();
    if !reserve(&mut state.state.lock().expect("quit state")) {
        return Err(std::io::Error::other("앱 종료를 준비하고 있습니다").into());
    }
    let result = create();
    state.state.lock().expect("quit state").complete_window();
    state.changed.notify_one();
    result
}
