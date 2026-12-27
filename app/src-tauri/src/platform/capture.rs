//! A preloaded hidden window; showing capture never focuses the main application.
use super::quit::QuitState;
pub use crate::core::quit::CAPTURE as LABEL;
use crate::core::{
    capture_load::{CaptureLoad, Request},
    connection::IpcError,
    presence::Signal,
    quit::CaptureDraft,
};
use std::{sync::Mutex, time::Instant};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

#[derive(Default)]
pub struct Capture {
    shown: Mutex<Option<Instant>>,
    load: CaptureLoad,
}

pub fn preload(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        app.state::<Capture>().load.wait_for_paint().await;
        request(&app, Request::Preload);
    });
}
pub(super) fn first_paint(app: &AppHandle) {
    app.state::<Capture>().load.first_paint();
}
fn ensure(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    if let Some(window) = app.get_webview_window(LABEL) {
        return Ok(window);
    }
    super::quit::capture_admission(app, || {
        let window =
            WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("/popout/capture".into()))
                .title("빠른 캡처")
                .inner_size(520.0, 220.0)
                .visible(false)
                .focused(false)
                .always_on_top(true)
                .decorations(false)
                .resizable(false)
                .skip_taskbar(true)
                .disable_drag_drop_handler()
                .build()?;
        super::window::disable_browser_accelerators_and_show(&window, false, false)?;
        Ok(window)
    })
}
pub(crate) fn can_show(app: &AppHandle) -> bool {
    app.state::<QuitState>()
        .state
        .lock()
        .expect("quit state")
        .can_show_capture()
}
pub fn show(app: &AppHandle) {
    request(app, Request::Show);
}
fn request(app: &AppHandle, action: Request) {
    if !can_show(app) {
        return;
    }
    let capture = app.state::<Capture>();
    if action == Request::Show {
        *capture.shown.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }
    if !capture.load.begin(action) {
        return;
    }
    if let Some(window) = app.get_webview_window(LABEL) {
        complete(app, Ok(window));
        return;
    }
    // A shortcut or tray event can arrive before preload. Building a WebView
    // in a synchronous Windows event handler can deadlock WebView2.
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        complete(&app, ensure(&app));
    });
}
fn complete(app: &AppHandle, result: tauri::Result<WebviewWindow>) {
    let action = app.state::<Capture>().load.finish();
    let result = result.and_then(|window| {
        if action == Request::Show {
            super::window::disable_browser_accelerators_and_show(&window, true, true)?;
        }
        Ok(())
    });
    if let Err(error) = result {
        eprintln!("Cannot open quick capture: {error}");
    }
}
pub(super) fn shown(app: &AppHandle) {
    if let Err(error) = app.emit_to(LABEL, "capture://show", ()) {
        eprintln!("Cannot notify quick capture: {error}");
    }
}
fn only_capture(window: &WebviewWindow) -> Result<(), IpcError> {
    if window.label() != LABEL {
        return Err(IpcError::new("빠른 캡처 창에서만 사용할 수 있습니다"));
    }
    Ok(())
}
#[tauri::command]
pub fn capture_hide(window: WebviewWindow) -> Result<(), IpcError> {
    only_capture(&window)?;
    window.hide().map_err(|e| IpcError::new(e.to_string()))?;
    super::presence::report(window.app_handle(), LABEL, Signal::Hidden);
    Ok(())
}
#[tauri::command]
pub fn capture_ready(window: WebviewWindow, app: AppHandle) -> Result<(), IpcError> {
    only_capture(&window)?;
    if window
        .is_visible()
        .map_err(|e| IpcError::new(e.to_string()))?
        && let Some(start) = app
            .state::<Capture>()
            .shown
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    {
        eprintln!("capture-ready elapsed_ms={}", start.elapsed().as_millis());
    }
    Ok(())
}
/// The report and the final authorization share one lock, including on the updater path.
#[tauri::command]
pub fn capture_draft(
    window: WebviewWindow,
    lease: u64,
    revision: u64,
    has_draft: bool,
) -> Result<bool, IpcError> {
    only_capture(&window)?;
    let state = window.state::<QuitState>();
    let accepted = state
        .state
        .lock()
        .expect("quit state")
        .report_capture(CaptureDraft {
            lease,
            revision,
            has_draft,
        });
    state.changed.notify_one();
    Ok(accepted)
}
/// A live but unregistered or unreported renderer is unknown, even during startup.
#[tauri::command]
pub fn capture_has_draft(window: WebviewWindow) -> Result<CaptureDraft, IpcError> {
    super::preferences::main_only(&window)?;
    let state = window.state::<QuitState>();
    let quit = state.state.lock().expect("quit state");
    quit.capture_draft(window.get_webview_window(LABEL).is_some())
        .ok_or_else(|| IpcError::new("빠른 캡처 초안을 확인하지 못했습니다"))
}
/// [캡처 열기] in the quit confirmation.
#[tauri::command]
pub async fn capture_open(window: WebviewWindow, app: AppHandle) -> Result<(), IpcError> {
    super::preferences::main_only(&window)?;
    show(&app);
    Ok(())
}
