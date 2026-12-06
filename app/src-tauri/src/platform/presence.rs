//! Tells each window's page whether its window is on screen; the decisions are `core::presence`.
use crate::core::presence::{self, EVENT, Shown, Signal};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow, Window, WindowEvent};

#[derive(Default)]
pub struct Presence(Mutex<presence::Presence>);

/// Call sites that hide or show a window report what they just did; they do not read it back.
pub fn report(app: &AppHandle, label: &str, signal: Signal) {
    let update = {
        let state = app.state::<Presence>();
        let mut presence = state.0.lock().unwrap_or_else(|error| error.into_inner());
        presence.report(label, signal)
    };
    // Emit after dropping the mutex so reentrant window events cannot deadlock; the monotonic
    // sequence number preserves ordering on the renderer even across concurrent emissions.
    if let Some((shown, sequence)) = update
        && let Err(error) = app.emit_to(
            label,
            EVENT,
            Shown {
                label,
                shown,
                sequence,
            },
        )
    {
        eprintln!("Cannot report window state: {error}");
    }
}
/// Minimize and restore arrive as size events. A focused window is on screen.
pub fn window_event(window: &Window, event: &WindowEvent) {
    let signal = match event {
        WindowEvent::Resized(_) => {
            presence::observed(window.is_visible().ok(), window.is_minimized().ok())
        }
        WindowEvent::Focused(true) => Signal::Focused,
        WindowEvent::Destroyed => {
            window
                .state::<Presence>()
                .0
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .forget(window.label());
            return;
        }
        _ => return,
    };
    report(window.app_handle(), window.label(), signal);
}
/// A page asks once it listens: a window that starts in the tray gets no event to learn from.
#[tauri::command]
pub fn window_shown(window: WebviewWindow, state: State<'_, Presence>) -> bool {
    let signal = presence::observed(window.is_visible().ok(), window.is_minimized().ok());
    let (shown, sequence) = state
        .0
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .answer(window.label(), signal);
    // If this observation flipped a previously reported opposite state, emit a superseding
    // sequenced event after unlocking so a delayed in-flight `report()` cannot revert it.
    if let Some(sequence) = sequence
        && let Err(error) = window.app_handle().emit_to(
            window.label(),
            EVENT,
            Shown {
                label: window.label(),
                shown,
                sequence,
            },
        )
    {
        eprintln!("Cannot report window state: {error}");
    }
    shown
}
