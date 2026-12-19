use tauri::{AppHandle, Listener, Manager, PhysicalPosition, PhysicalSize};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings3;
use windows::core::Interface;

use crate::core::{
    geometry::{initial_size, minimum_size},
    presence::Signal,
};

pub fn configure_main(app: &AppHandle, focus: bool, minimized: bool) -> tauri::Result<()> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| tauri::Error::Io(std::io::Error::other("main window is missing")))?;
    // A popout asks the main Shell to navigate. Restore even a hidden or minimized host
    // without granting webviews permission to show other windows.
    let host = app.clone();
    window.listen("devbox://open-main", move |_| focus_main(&host));
    if let Some(monitor) = window.current_monitor()? {
        let area = monitor.work_area();
        let scale = monitor.scale_factor();
        // Tauri size setters use client bounds; work area and position use outer bounds.
        let outer = window.outer_size()?;
        let inner = window.inner_size()?;
        let frame = (
            outer.width.saturating_sub(inner.width),
            outer.height.saturating_sub(inner.height),
        );
        let (width, height) = initial_size(area.size.width, area.size.height, scale, frame);
        let (min_width, min_height) = minimum_size(area.size.width, area.size.height, scale, frame);
        window.set_min_size(Some(PhysicalSize::new(min_width, min_height)))?;
        window.set_size(PhysicalSize::new(width, height))?;
        window.set_position(PhysicalPosition::new(
            area.position.x + ((area.size.width.saturating_sub(width + frame.0)) / 2) as i32,
            area.position.y + ((area.size.height.saturating_sub(height + frame.1)) / 2) as i32,
        ))?;
    }
    disable_browser_accelerators_and_show(
        &window,
        focus,
        crate::core::intents::reveal_on_start(minimized, focus)
            || !super::tray::available(app, "main"),
    )
}

pub(crate) fn disable_browser_accelerators_and_show(
    window: &tauri::WebviewWindow,
    focus: bool,
    reveal: bool,
) -> tauri::Result<()> {
    let ready_window = window.clone();
    // with_webview dispatches onto the UI thread; waiting for it here can deadlock.
    // Only reveal the window after the actual COM operation succeeds.
    window.with_webview(move |webview| {
        // A show requested just before a quit round can reach the UI thread after it starts.
        let capture = ready_window.label() == super::capture::LABEL;
        if capture && reveal && !super::capture::can_show(ready_window.app_handle()) {
            return;
        }
        // SAFETY: Tauri supplies this window's live controller on its UI thread.
        let result = unsafe {
            webview
                .controller()
                .CoreWebView2()
                .and_then(|core| core.Settings())
                .and_then(|settings| settings.cast::<ICoreWebView2Settings3>())
                .and_then(|settings| settings.SetAreBrowserAcceleratorKeysEnabled(false))
        };
        let is_main = ready_window.label() == "main";
        if let Err(error) = result {
            eprintln!(
                "Cannot disable WebView2 browser accelerators ({}): {error}",
                ready_window.label()
            );
            if is_main {
                ready_window.app_handle().exit(1);
            } else if !capture {
                let _ = ready_window.destroy();
            }
            return;
        }
        if reveal {
            if let Err(error) = ready_window.show() {
                eprintln!("Cannot show window ({}): {error}", ready_window.label());
                if is_main {
                    ready_window.app_handle().exit(1);
                } else if !capture {
                    let _ = ready_window.destroy();
                }
                return;
            }
            let minimized = ready_window.is_minimized().unwrap_or(false);
            report(&ready_window, Signal::Revealed { minimized });
        }
        if focus {
            match ready_window
                .unminimize()
                .and_then(|()| ready_window.set_focus())
            {
                Ok(()) => report(&ready_window, Signal::Focused),
                Err(error) => eprintln!("Cannot focus window: {error}"),
            }
        }
    })
}

pub fn focus_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        if let Err(error) = window.unminimize().and_then(|()| window.show()) {
            eprintln!("Cannot show main window: {error}");
            return;
        }
        let minimized = window.is_minimized().unwrap_or(false);
        report(&window, Signal::Revealed { minimized });
        match window.set_focus() {
            Ok(()) => report(&window, Signal::Focused),
            Err(error) => eprintln!("Cannot focus main window: {error}"),
        }
    }
}
/// Tells the window's page what was just done to the window.
fn report(window: &tauri::WebviewWindow, signal: Signal) {
    super::presence::report(window.app_handle(), window.label(), signal);
}
