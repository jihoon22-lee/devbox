//! The delayed preload and explicit opens share one window creation. A show
//! arriving during a build upgrades the request without waiting on the UI.
use std::{sync::Mutex, time::Duration};
use tokio::sync::Notify;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Preload,
    Show,
}

#[derive(Default)]
pub struct CaptureLoad {
    paint: Notify,
    pending: Mutex<Option<Request>>,
}

impl CaptureLoad {
    pub fn first_paint(&self) {
        // One waiter. An early signal leaves a permit before the task starts.
        self.paint.notify_one();
    }

    pub async fn wait_for_paint(&self) {
        // The main window may start in the tray or on another section.
        let _ = tokio::time::timeout(Duration::from_secs(3), self.paint.notified()).await;
    }

    pub fn begin(&self, request: Request) -> bool {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let owner = pending.is_none();
        if owner || request == Request::Show {
            *pending = Some(request);
        }
        owner
    }

    pub fn finish(&self) -> Request {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .expect("one completion per capture load")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::Instant;

    #[tokio::test(start_paused = true)]
    async fn paint_unblocks_preload_before_or_during_the_wait() {
        let load = CaptureLoad::default();
        let start = Instant::now();
        load.first_paint();
        load.wait_for_paint().await;
        assert_eq!(start.elapsed(), Duration::ZERO);
        tokio::join!(load.wait_for_paint(), async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            load.first_paint();
        });
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[tokio::test(start_paused = true)]
    async fn a_minimized_or_non_agent_start_does_not_require_a_paint() {
        let load = CaptureLoad::default();
        let start = Instant::now();
        load.wait_for_paint().await;
        assert_eq!(start.elapsed(), Duration::from_secs(3));
    }

    #[test]
    fn one_builder_honours_show_in_either_order_and_releases_after_failure() {
        let load = CaptureLoad::default();
        for (first, second, expected) in [
            (Request::Show, Request::Preload, Request::Show),
            (Request::Preload, Request::Show, Request::Show),
            (Request::Show, Request::Show, Request::Show),
            (Request::Preload, Request::Preload, Request::Preload),
        ] {
            assert!(load.begin(first));
            assert!(!load.begin(second));
            assert_eq!(load.finish(), expected);
        }
        assert!(load.begin(Request::Show));
        assert_eq!(load.finish(), Request::Show);
    }

    fn flat(source: &str) -> String {
        source.split_whitespace().collect()
    }

    #[test]
    fn preload_follows_main_setup_and_a_first_paint_signal_or_timeout() {
        let app = flat(include_str!("../lib.rs"));
        let (_, configured) = app
            .split_once("window::configure_main(app.handle(),focus,minimized)?;")
            .unwrap();
        assert!(configured.contains("platform::capture::preload(app.handle());"));
        assert!(!app.contains("platform::capture::initialize("));
        let capture = flat(include_str!("../platform/capture.rs"));
        assert!(capture.contains("load.wait_for_paint().await;request(&app,Request::Preload);"));
        let paint = flat(include_str!("../platform/paint_trace.rs"));
        let (_, logged) = paint.split_once("elapsed_ms={}visible={visible}").unwrap();
        assert!(logged.contains("super::capture::first_paint(window.app_handle());"));
        assert_eq!(paint.matches("super::capture::first_paint(").count(), 1);
    }

    #[test]
    fn explicit_show_skips_wait_and_only_a_new_window_uses_a_worker() {
        let capture = flat(include_str!("../platform/capture.rs"));
        assert!(capture.contains("pubfnshow(app:&AppHandle){request(app,Request::Show);"));
        let (_, request) = capture.split_once("fnrequest(").unwrap();
        let (hot, cold) = request
            .split_once("tauri::async_runtime::spawn_blocking(")
            .unwrap();
        assert!(hot.contains(".load.begin("));
        assert!(hot.contains("app.get_webview_window(LABEL)"));
        assert!(hot.contains("complete(app,Ok(window));return;"));
        assert!(!hot.contains("wait_for_paint"));
        assert!(cold.contains("ensure(&app)"));
        assert_eq!(capture.matches("WebviewWindowBuilder::new(").count(), 1);
        assert!(capture.contains(".visible(false)"));
        assert!(
            capture.contains(".focused(false)"),
            "WebView2 must not move focus during preload"
        );
        assert!(capture.contains("ifaction==Request::Show{super::window::disable_browser_accelerators_and_show(&window,true,true)?;"));
        assert!(capture.contains("super::quit::capture_admission("));
        let quit = flat(include_str!("../platform/quit.rs"));
        assert!(quit.contains("Quit::reserve_capture"));
        let window = flat(include_str!("../platform/window.rs"));
        assert!(window.contains("if!super::capture::can_show(ready_window.app_handle())"));
    }
}
