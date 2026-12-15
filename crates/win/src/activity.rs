//! Foreground-window activity collector (01 §6.1). A dedicated thread owns two
//! WinEvent hooks (foreground change, foreground title change) and a 5 s input
//! timer. It reports raw observations to a sink; consent, pause, privacy rules
//! and numbering belong to the caller. `Tracker` is the platform-independent
//! decision logic, tested on Linux.
use devbox_activity::model::event::{Observation, ObservationKind};

/// Input timer period.
pub const TICK_MS: u32 = 5_000;
/// An input heartbeat once the last input advanced this far.
pub const HEARTBEAT_MS: i64 = 30_000;
/// Ticks further apart than this mean the system slept (or the thread stalled).
pub const GAP_MS: i64 = 2 * TICK_MS as i64;

/// `(app, title)` of the foreground window.
pub type Window = (String, Option<String>);

#[derive(Debug, Default)]
pub(crate) struct Tracker {
    current: Option<Window>,
    idle: bool,
    heartbeat_input_ms: i64,
    /// `(monotonic ms, last input)` of the previous tick.
    previous_tick: Option<(i64, i64)>,
}

fn observation(
    kind: ObservationKind,
    window: Option<&Window>,
    at_ms: i64,
    last_input_ms: i64,
) -> Observation {
    Observation {
        seq: 0,
        at_ms,
        kind,
        app: window.map(|w| w.0.clone()),
        title: window.and_then(|w| w.1.clone()),
        last_input_ms,
    }
}

impl Tracker {
    /// The foreground window or its title changed. The same app and title in a
    /// row is not reported; while idle it is only remembered.
    pub(crate) fn foreground(
        &mut self,
        window: Window,
        at_ms: i64,
        last_input_ms: i64,
    ) -> Option<Observation> {
        if self.current.as_ref() == Some(&window) {
            return None;
        }
        self.current = Some(window);
        if self.idle {
            return None;
        }
        self.heartbeat_input_ms = last_input_ms;
        Some(observation(
            ObservationKind::Foreground,
            self.current.as_ref(),
            at_ms,
            last_input_ms,
        ))
    }

    /// The input timer: idle once past the threshold, the current window again
    /// when input resumes, otherwise a heartbeat every 30 s of input progress.
    /// A gap over `GAP_MS` on the monotonic clock (`monotonic_ms`, counting
    /// sleep) is a suspend: idle at the last input seen before it, so waking
    /// input never stretches the session across the sleep (v0.9.0's 10 s rule).
    /// When `since_input_ms` is `None` (`GetLastInputInfo` failed, e.g. on lock
    /// screen or UAC), never fabricate active input or wake from idle.
    pub(crate) fn tick(
        &mut self,
        at_ms: i64,
        monotonic_ms: i64,
        since_input_ms: Option<i64>,
        threshold_ms: i64,
        window: impl FnOnce() -> Option<Window>,
    ) -> Option<Observation> {
        let Some(since_input_ms) = since_input_ms else {
            let previous = self.previous_tick;
            let last_input_ms = previous
                .map(|(_, before_ms)| before_ms.max(self.heartbeat_input_ms))
                .unwrap_or(self.heartbeat_input_ms);
            self.previous_tick = Some((monotonic_ms, last_input_ms));
            if let Some((tick_ms, before_ms)) = previous
                && monotonic_ms.saturating_sub(tick_ms) > GAP_MS
                && !self.idle
            {
                self.idle = true;
                return Some(observation(ObservationKind::Idle, None, at_ms, before_ms));
            }
            if !self.idle
                && last_input_ms > 0
                && at_ms.saturating_sub(last_input_ms) >= threshold_ms
            {
                self.idle = true;
                return Some(observation(
                    ObservationKind::Idle,
                    None,
                    at_ms,
                    last_input_ms,
                ));
            }
            return None;
        };
        let last_input_ms = at_ms.saturating_sub(since_input_ms.max(0));
        let previous = self.previous_tick.replace((monotonic_ms, last_input_ms));
        if let Some((tick_ms, before_ms)) = previous
            && monotonic_ms.saturating_sub(tick_ms) > GAP_MS
            && !self.idle
        {
            self.idle = true;
            return Some(observation(ObservationKind::Idle, None, at_ms, before_ms));
        }
        if since_input_ms >= threshold_ms {
            if self.idle {
                return None;
            }
            self.idle = true;
            return Some(observation(
                ObservationKind::Idle,
                None,
                at_ms,
                last_input_ms,
            ));
        }
        if self.idle {
            self.idle = false;
            if let Some(now) = window() {
                self.current = Some(now);
            }
            self.heartbeat_input_ms = last_input_ms;
            return self
                .current
                .as_ref()
                .map(|w| observation(ObservationKind::Foreground, Some(w), at_ms, last_input_ms));
        }
        if last_input_ms - self.heartbeat_input_ms < HEARTBEAT_MS {
            return None;
        }
        self.heartbeat_input_ms = last_input_ms;
        Some(observation(
            ObservationKind::Input,
            self.current.as_ref(),
            at_ms,
            last_input_ms,
        ))
    }
}

fn read_caption(copy: impl FnOnce(&mut [u16]) -> i32) -> Option<String> {
    // Reserve a lookahead unit and the NUL. A full previous buffer could be the
    // start of a longer word. Discard it before trimming or applying privacy rules.
    const LIMIT: usize = 4096;
    let mut buffer = [0u16; LIMIT + 2];
    let copied = usize::try_from(copy(&mut buffer)).ok()?;
    if copied == 0 || copied > LIMIT {
        return None;
    }
    let title = String::from_utf16(&buffer[..copied])
        .ok()?
        .trim()
        .to_owned();
    (!title.is_empty()).then_some(title)
}

#[cfg(test)]
#[path = "activity_tests.rs"]
mod tests;

#[cfg(windows)]
pub use native::{CollectorHandle, start};

#[cfg(windows)]
mod native {
    use super::{TICK_MS, Tracker, Window};
    use devbox_activity::model::event::Observation;
    use devbox_activity::model::idle::duration_from_input_ticks;
    use std::cell::RefCell;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, Ordering};
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
    use windows::Win32::System::SystemInformation::GetTickCount64;
    use windows::Win32::System::Threading::{
        GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows::Win32::UI::WindowsAndMessaging::{
        CHILDID_SELF, DispatchMessageW, EVENT_OBJECT_NAMECHANGE, EVENT_SYSTEM_FOREGROUND,
        GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, InternalGetWindowText,
        KillTimer, MSG, OBJID_WINDOW, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer,
        WINEVENT_OUTOFCONTEXT, WM_QUIT, WM_TIMER,
    };
    use windows::core::PWSTR;

    type Sink = Box<dyn Fn(Observation) + Send>;

    struct Thread {
        tracker: Tracker,
        sink: Sink,
        threshold_ms: Arc<AtomicI64>,
    }
    thread_local! {
        // WinEvent callbacks carry no context; out-of-context hooks are called
        // on the thread that set them, so its state lives here.
        static STATE: RefCell<Option<Thread>> = const { RefCell::new(None) };
    }

    /// Owns the hook thread; `stop` (or drop) unhooks and joins it.
    pub struct CollectorHandle {
        thread_id: u32,
        join: Option<std::thread::JoinHandle<()>>,
    }
    impl CollectorHandle {
        pub fn stop(mut self) {
            self.shutdown();
        }
        fn shutdown(&mut self) {
            if let Some(join) = self.join.take() {
                // SAFETY: posts a message with no pointers to the hook thread's
                // queue, which exists before its id is published.
                let _ =
                    unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
                let _ = join.join();
            }
        }
    }
    impl Drop for CollectorHandle {
        fn drop(&mut self) {
            self.shutdown();
        }
    }

    fn now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }

    /// Milliseconds since the last user input (low 32-bit tick domain), or `None`
    /// when `GetLastInputInfo` fails (e.g. lock screen / UAC secure desktop).
    fn since_input_ms() -> Option<i64> {
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        // SAFETY: `info` is a live, correctly sized LASTINPUTINFO.
        if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
            return None;
        }
        // SAFETY: no arguments.
        Some(duration_from_input_ticks(
            unsafe { GetTickCount64() },
            info.dwTime,
        ))
    }

    struct OwnedHandle(windows::Win32::Foundation::HANDLE);
    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            // SAFETY: handle was opened by `OpenProcess` and is closed once here.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    struct HookCleanup {
        timer: usize,
        hooks: [HWINEVENTHOOK; 2],
    }
    impl Drop for HookCleanup {
        fn drop(&mut self) {
            // SAFETY: only handles created on this thread are released here.
            unsafe {
                if self.timer != 0 {
                    let _ = KillTimer(None, self.timer);
                }
                for hook in self.hooks.into_iter().filter(|h| !h.is_invalid()) {
                    let _ = UnhookWinEvent(hook);
                }
            }
            STATE.with(|state| state.borrow_mut().take());
        }
    }

    fn app_name(hwnd: HWND) -> String {
        let mut pid = 0u32;
        // SAFETY: reads the window's owner into a live u32; a stale handle returns 0.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 {
            return "unknown".into();
        }
        // SAFETY: no pointers; `OwnedHandle` closes the handle on every exit path.
        let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
        else {
            return "unknown".into();
        };
        let process = OwnedHandle(process);
        let mut buffer = [0u16; 1024];
        let mut len = buffer.len() as u32;
        // SAFETY: `buffer` holds `len` u16s and outlives the call; `process` is open.
        let named = unsafe {
            QueryFullProcessImageNameW(
                process.0,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut len,
            )
        };
        if named.is_err() {
            return "unknown".into();
        }
        let path = String::from_utf16_lossy(&buffer[..len as usize]);
        match path.rsplit(['\\', '/']).next() {
            Some(name) if !name.is_empty() => name.to_string(),
            _ => "unknown".into(),
        }
    }

    /// The stored caption. Unlike `GetWindowTextW` this never sends
    /// `WM_GETTEXT`, so the hook thread cannot wait on devbox's own UI thread
    /// while that thread joins it (`stop`).
    fn title(hwnd: HWND) -> Option<String> {
        // SAFETY: the slice is live and its length bounds the copy; a stale handle yields 0.
        super::read_caption(|buffer| unsafe { InternalGetWindowText(hwnd, buffer) })
    }

    fn foreground() -> Option<(HWND, Window)> {
        // SAFETY: no arguments; may return a null handle.
        let hwnd = unsafe { GetForegroundWindow() };
        (!hwnd.is_invalid()).then(|| (hwnd, (app_name(hwnd), title(hwnd))))
    }

    fn with_state(f: impl FnOnce(&mut Thread)) {
        STATE.with(|state| {
            if let Ok(mut state) = state.try_borrow_mut()
                && let Some(state) = state.as_mut()
            {
                f(state);
            }
        });
    }

    fn report_foreground() {
        let Some(since) = since_input_ms() else {
            return;
        };
        let Some((_, window)) = foreground() else {
            return;
        };
        let at = now_ms();
        let last_input = at.saturating_sub(since.max(0));
        with_state(|s| {
            if let Some(o) = s.tracker.foreground(window, at, last_input) {
                (s.sink)(o);
            }
        });
    }

    unsafe extern "system" fn on_event(
        _hook: HWINEVENTHOOK,
        event: u32,
        hwnd: HWND,
        object: i32,
        child: i32,
        _thread: u32,
        _time: u32,
    ) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if event == EVENT_OBJECT_NAMECHANGE {
                // Only the foreground window's own title, not its controls or other windows.
                // SAFETY: no arguments.
                let foreground = unsafe { GetForegroundWindow() };
                if hwnd != foreground || object != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 {
                    return;
                }
            }
            report_foreground();
        }));
    }

    fn tick() {
        let at = now_ms();
        let since = since_input_ms();
        with_state(|s| {
            let threshold = s.threshold_ms.load(Ordering::Relaxed);
            // SAFETY: no arguments; counts time spent asleep, unlike `Instant`.
            let monotonic = unsafe { GetTickCount64() } as i64;
            if let Some(o) = s.tracker.tick(at, monotonic, since, threshold, || {
                foreground().map(|(_, w)| w)
            }) {
                (s.sink)(o);
            }
        });
    }

    fn run(
        sink: Sink,
        threshold_ms: Arc<AtomicI64>,
        ready: std::sync::mpsc::Sender<std::io::Result<u32>>,
    ) {
        let mut msg = MSG::default();
        // SAFETY: `msg` is live; this creates the thread's queue so the id
        // published below can receive WM_QUIT immediately.
        let _ = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE) };
        STATE.with(|state| {
            *state.borrow_mut() = Some(Thread {
                tracker: Tracker::default(),
                sink,
                threshold_ms,
            })
        });
        // SAFETY: `on_event` is a 'static callback; out-of-context hooks are
        // delivered to this thread while it pumps messages below.
        let hooks = unsafe {
            [
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(on_event),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                ),
                SetWinEventHook(
                    EVENT_OBJECT_NAMECHANGE,
                    EVENT_OBJECT_NAMECHANGE,
                    None,
                    Some(on_event),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                ),
            ]
        };
        // SAFETY: a thread timer without a window or callback posts WM_TIMER here.
        let timer = unsafe { SetTimer(None, 0, TICK_MS, None) };
        let _cleanup = HookCleanup { timer, hooks };
        if hooks.iter().any(|h| h.is_invalid()) || timer == 0 {
            let _ = ready.send(Err(std::io::Error::other("activity hook setup failed")));
        } else {
            // SAFETY: no arguments.
            let _ = ready.send(Ok(unsafe { GetCurrentThreadId() }));
            report_foreground();
            // SAFETY: `msg` is live for each call; 0 is WM_QUIT and -1 an error.
            while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                if msg.message == WM_TIMER && msg.hwnd.is_invalid() {
                    tick();
                } else {
                    // SAFETY: dispatches a message this thread just received.
                    unsafe { DispatchMessageW(&msg) };
                }
            }
        }
    }

    /// Starts the hook thread. It reports the current window at once, then
    /// changes, idle and heartbeats. `threshold_ms` is read at every tick.
    pub fn start(
        threshold_ms: Arc<AtomicI64>,
        sink: impl Fn(Observation) + Send + 'static,
    ) -> std::io::Result<CollectorHandle> {
        let (ready, started) = std::sync::mpsc::channel();
        let sink: Sink = Box::new(sink);
        let join = std::thread::Builder::new()
            .name("devbox-activity".into())
            .spawn(move || run(sink, threshold_ms, ready))?;
        match started.recv() {
            Ok(Ok(thread_id)) => Ok(CollectorHandle {
                thread_id,
                join: Some(join),
            }),
            Ok(Err(error)) => {
                let _ = join.join();
                Err(error)
            }
            Err(_) => {
                let _ = join.join();
                Err(std::io::Error::other("activity hook thread ended"))
            }
        }
    }
}
