//! All HWND and WebView2 work runs on this STA. A timer wakes the message
//! pump for shutdown and queue servicing, including during async COM setup.
use super::{Command, WindowEvent, browser::Browser, profile::Profile};
use crate::core::mcp_window::WindowAction;
use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};
use tauri::ipc::Channel;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC, ICoreWebView2Controller,
};
use windows::{
    Win32::{
        Foundation::{E_FAIL, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        },
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            LibraryLoader::GetModuleHandleW,
        },
        UI::WindowsAndMessaging::*,
    },
    core::{Error, PCWSTR, Result, w},
};

const CLASS: PCWSTR = w!("Devbox.MCP.Isolated.Host");
const TITLE: PCWSTR = w!("Devbox · MCP 앱 · 격리된 화면");
const TIMER: usize = 1;
const STARTUP: Duration = Duration::from_secs(30);

// The dedicated thread creates exactly one window. Never re-enter WebView2
// from a synchronous window procedure or put application pointers on HWNDs.
thread_local! {
    static CLOSED:Cell<bool>=const{Cell::new(false)};
    static DESTROYED:Cell<bool>=const{Cell::new(false)};
    static MOVED:Cell<bool>=const{Cell::new(true)};
    static FOCUSED:Cell<bool>=const{Cell::new(false)};
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_CLOSE => {
            CLOSED.set(true);
            return LRESULT(0);
        }
        WM_DESTROY => {
            DESTROYED.set(true);
            CLOSED.set(true);
        }
        WM_SIZE | WM_MOVE => MOVED.set(true),
        WM_SETFOCUS => FOCUSED.set(true),
        _ => {}
    }
    // SAFETY: all other notifications go unmodified to the system procedure.
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: this guard is created after exactly one successful CoInitializeEx.
        unsafe {
            CoUninitialize();
        }
    }
}

struct Class(HINSTANCE);

impl Drop for Class {
    fn drop(&mut self) {
        // SAFETY: the only window of this class has already been destroyed.
        unsafe {
            let _ = UnregisterClassW(CLASS, Some(self.0));
        }
    }
}

pub(super) struct Frame {
    pub(super) hwnd: HWND,
    owner: HWND,
    _class: Class,
    pub(super) stop: Arc<AtomicBool>,
    deadline: Instant,
}

impl Frame {
    fn new(owner: HWND, stop: Arc<AtomicBool>) -> Result<Self> {
        // SAFETY: all pointers refer to static strings or live stack storage;
        // the module is the running binary and the parent is Devbox's HWND.
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(PCWSTR::null())?.into();
            let class = WNDCLASSW {
                hInstance: instance,
                lpszClassName: CLASS,
                lpfnWndProc: Some(procedure),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(Error::from_thread());
            }
            let class = Class(instance);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS,
                TITLE,
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                780,
                680,
                Some(owner),
                None,
                Some(instance),
                None,
            )?;
            let frame = Self {
                hwnd,
                owner,
                _class: class,
                stop,
                deadline: Instant::now() + STARTUP,
            };
            if SetTimer(Some(hwnd), TIMER, 40, None) == 0 {
                return Err(E_FAIL.into());
            }
            frame.resize(740, 620)?;
            Ok(frame)
        }
    }

    fn stopped(&self) -> bool {
        // SAFETY: IsWindow accepts handles that have already become invalid.
        let missing = unsafe {
            !IsWindow(Some(self.hwnd)).as_bool()
                || !IsWindow(Some(self.owner)).as_bool()
                || !IsWindowVisible(self.owner).as_bool()
        };
        CLOSED.get() || missing || self.stop.load(Ordering::Acquire)
    }

    fn pump(&self) -> Result<()> {
        let mut message = MSG::default();
        // SAFETY: only pump the creating thread's queue. The non-null timer
        // wakes GetMessage even if the browser never answers an async call.
        unsafe {
            match GetMessageW(&mut message, None, 0, 0).0 {
                -1 => return Err(Error::from_thread()),
                0 => CLOSED.set(true),
                _ => {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
        Ok(())
    }

    pub(super) fn wait<T>(&self, rx: Receiver<Result<T>>) -> Result<T> {
        loop {
            if self.stopped() || Instant::now() >= self.deadline {
                return Err(E_FAIL.into());
            }
            match rx.try_recv() {
                Ok(result) => return result,
                Err(TryRecvError::Disconnected) => return Err(E_FAIL.into()),
                Err(TryRecvError::Empty) => self.pump()?,
            }
        }
    }

    fn resize(&self, width: u32, height: u32) -> Result<()> {
        let mut area = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut rect = RECT {
            right: width.clamp(280, 1600) as i32,
            bottom: height.clamp(180, 1200) as i32,
            ..Default::default()
        };
        let mut window = RECT::default();
        // SAFETY: valid HWND and stack buffers; only change this window,
        // without stealing focus or leaving its monitor's working area.
        unsafe {
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(monitor, &mut area).ok()?;
            AdjustWindowRectEx(
                &mut rect,
                WS_OVERLAPPEDWINDOW,
                false,
                WINDOW_EX_STYLE::default(),
            )?;
            GetWindowRect(self.hwnd, &mut window)?;
            let work = area.rcWork;
            let w = (rect.right - rect.left).min(work.right - work.left);
            let h = (rect.bottom - rect.top).min(work.bottom - work.top);
            if w <= 0 || h <= 0 {
                return Err(E_FAIL.into());
            }
            let x = window.left.clamp(work.left, work.right - w);
            let y = window.top.clamp(work.top, work.bottom - h);
            SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE)?;
        }
        Ok(())
    }

    fn sync(&self, controller: &ICoreWebView2Controller) -> Result<()> {
        // SAFETY: the controller and parent window are both owned by this STA.
        unsafe {
            if MOVED.replace(false) {
                let mut bounds = RECT::default();
                GetClientRect(self.hwnd, &mut bounds)?;
                if bounds.right > 0 && bounds.bottom > 0 {
                    controller.SetBounds(bounds)?;
                }
                controller.NotifyParentWindowPositionChanged()?;
            }
            if FOCUSED.replace(false)
                && IsWindowVisible(self.hwnd).as_bool()
                && !IsIconic(self.hwnd).as_bool()
            {
                controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)?;
            }
        }
        Ok(())
    }

    fn show(&self, controller: &ICoreWebView2Controller, visible: bool) -> Result<()> {
        // SAFETY: hide the top-level window before acknowledging a hide.
        unsafe {
            if !visible {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            if visible && self.stopped() {
                return Err(E_FAIL.into());
            }
            controller.SetIsVisible(visible)?;
            if visible {
                let _ = ShowWindow(self.hwnd, SW_SHOW);
            }
        }
        Ok(())
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        // SAFETY: the controller was closed first. Destroy only the original
        // HWND, never a recycled handle after WM_DESTROY.
        unsafe {
            if !DESTROYED.get() && IsWindow(Some(self.hwnd)).as_bool() {
                let _ = KillTimer(Some(self.hwnd), TIMER);
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

pub(super) fn main_visible(main: usize) -> bool {
    // SAFETY: callers supply a handle previously obtained from Tauri; this
    // query neither dispatches a main-thread command nor borrows the window.
    unsafe { IsWindowVisible(HWND(main as *mut _)).as_bool() }
}

pub(super) fn run(
    main: usize,
    stop: &Arc<AtomicBool>,
    receiver: Receiver<Command>,
    sink: Channel<WindowEvent>,
    profile: &mut Profile,
) -> Result<()> {
    let owner = HWND(main as *mut _);
    // SAFETY: the main HWND came from Tauri. COM is initialized once on a
    // newly created thread; its guard outlives the controller and all callbacks.
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(owner, Some(&mut pid));
        if pid != std::process::id() || stop.load(Ordering::Acquire) {
            return Ok(());
        }
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    let _apartment = Apartment;
    let frame = Frame::new(owner, stop.clone())?;
    let browser = Browser::new(&frame, profile, sink)?;
    let controller = browser.controller();
    if !frame.stopped() {
        frame.sync(controller)?;
        frame.show(controller, true)?;
    }
    while !frame.stopped() {
        if browser.failed() || (!browser.ready() && Instant::now() >= frame.deadline) {
            return Err(E_FAIL.into());
        }
        frame.sync(controller)?;
        // Service a bounded batch so a busy sender cannot starve COM.
        for command in receiver.try_iter().take(8) {
            if frame.stopped() {
                return Ok(());
            }
            if command.done.is_closed() {
                return Err(E_FAIL.into());
            }
            match command.action {
                WindowAction::Ack { sequence } => browser.ack(sequence)?,
                WindowAction::Send { json } => browser.send(&json)?,
                WindowAction::Resize { width, height } => {
                    frame.resize(width, height)?;
                    frame.sync(controller)?;
                }
                WindowAction::Visible { show } => frame.show(controller, show)?,
                WindowAction::Close {} => return Ok(()),
            }
            let _ = command.done.send(());
        }
        frame.pump()?;
    }
    Ok(())
}
