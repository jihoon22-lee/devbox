//! WebView2 policy. No callback captures the controller, a frame or a view.
use super::WindowEvent;
use crate::core::{
    mcp_document::{HOST_URL, document, valid_message},
    mcp_window::{Delivery, Policy, frame_uri},
};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tauri::ipc::Channel;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, take_pwstr};
use windows::{
    Win32::{Foundation::E_FAIL, System::Com::IStream, UI::Shell::SHCreateMemStream},
    core::{BOOL, Error, HSTRING, Interface, PWSTR, Result, w},
};

pub(super) struct Guard {
    environment: ICoreWebView2Environment,
    forbidden: ICoreWebView2WebResourceResponse,
    policy: Cell<Policy>,
    sink: Channel<WindowEvent>,
    stop: Arc<AtomicBool>,
    pub(super) delivery: RefCell<Delivery>,
    usage: Cell<(Instant, usize, usize)>,
    pub(super) failed: Cell<bool>,
    pub(super) ready: Cell<bool>,
}

fn need<T>(value: Option<T>) -> Result<T> {
    value.ok_or_else(|| Error::from(E_FAIL))
}

fn get_string(get: impl FnOnce(*mut PWSTR) -> Result<()>) -> Result<String> {
    let mut output = PWSTR::null();
    let result = get(&mut output);
    let value = take_pwstr(output);
    result.map(|()| value)
}

impl Guard {
    fn active(&self) -> bool {
        !self.failed.get() && !self.stop.load(Ordering::Acquire)
    }

    pub(super) fn trusted(&self, view: &ICoreWebView2, sender: &str) -> Result<bool> {
        // SAFETY: this is the live top-level view, accessed only on the STA.
        let current = get_string(|out| unsafe { view.Source(out) })?;
        Ok(self.active() && self.policy.get().channel(&current, sender))
    }

    fn accept(&self, check: impl FnOnce(&mut Policy) -> bool) -> bool {
        let mut state = self.policy.get();
        let accepted = self.active() && check(&mut state);
        self.policy.set(state);
        accepted
    }

    fn message(
        &self,
        view: ICoreWebView2,
        args: ICoreWebView2WebMessageReceivedEventArgs,
    ) -> Result<()> {
        // SAFETY: COM allocates these output strings for the receiving STA.
        let sender = get_string(|out| unsafe { args.Source(out) })?;
        if !self.trusted(&view, &sender)? {
            return Err(E_FAIL.into());
        }
        let json = get_string(|out| unsafe { args.WebMessageAsJson(out) })?;
        if !valid_message(&json) {
            return Err(E_FAIL.into());
        }
        // Limit pressure on Tauri's main-window channel independently of
        // the per-message limit. Never log or parse a frame as a command.
        let (mut since, mut count, mut bytes) = self.usage.get();
        if since.elapsed() >= Duration::from_secs(1) {
            (since, count, bytes) = (Instant::now(), 0, 0);
        }
        if count >= 256 || bytes + json.len() > 4 * 1024 * 1024 {
            return Err(E_FAIL.into());
        }
        self.usage.set((since, count + 1, bytes + json.len()));
        let sequence = self
            .delivery
            .borrow_mut()
            .push(Instant::now(), json.len())
            .ok_or_else(|| Error::from(E_FAIL))?;
        self.sink
            .send(WindowEvent::Message { sequence, json })
            .map_err(|_| Error::from(E_FAIL))?;
        self.ready.set(true);
        Ok(())
    }

    fn resource(&self, args: ICoreWebView2WebResourceRequestedEventArgs) -> Result<()> {
        // SAFETY: respond synchronously on the STA. Install a denial before
        // inspecting any field so a failing accessor never forwards a request.
        unsafe {
            args.SetResponse(&self.forbidden)?;
            let request = args.Request()?;
            let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
            let mut source = COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_NONE;
            args.ResourceContext(&mut context)?;
            args.cast::<ICoreWebView2WebResourceRequestedEventArgs2>()?
                .RequestedSourceKind(&mut source)?;
            let url = get_string(|out| request.Uri(out))?;
            let method = get_string(|out| request.Method(out))?;
            let is_document = context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT
                && source == COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_DOCUMENT;
            if !self.accept(|gate| gate.resource(&url, &method, is_document)) {
                return Ok(());
            }
            let (html, headers) = need(document(&url))?;
            let body = need(SHCreateMemStream(Some(html.as_bytes())))?;
            let response = self.environment.CreateWebResourceResponse(
                &body,
                200,
                w!("OK"),
                &HSTRING::from(headers),
            )?;
            args.SetResponse(&response)
        }
    }

    fn navigate(&self, args: ICoreWebView2NavigationStartingEventArgs, top: bool) -> Result<()> {
        // SAFETY: cancellation is applied before examining untrusted fields.
        unsafe {
            args.SetCancel(true)?;
            let uri = get_string(|out| args.Uri(out))?;
            let mut redirect = BOOL::default();
            args.IsRedirected(&mut redirect)?;
            if redirect.as_bool() || !self.accept(|gate| gate.navigate(top, &uri)) {
                return Err(E_FAIL.into());
            }
            args.SetCancel(false)
        }
    }
}

fn guarded(weak: &Weak<Guard>, run: impl FnOnce(&Rc<Guard>) -> Result<()>) -> Result<()> {
    let guard = need(weak.upgrade())?;
    let result = run(&guard);
    if result.is_err() {
        guard.failed.set(true);
    }
    result
}

// Callbacks are bound on the STA. Controller.Close releases all event handlers;
// weak ownership makes late callbacks harmless even on partial initialization.
macro_rules! listen {
    ($gate:expr,$view:ident,$method:ident,$handler:ident,|$g:ident,$from:ident,$args:ident| $body:block) => {{
        let weak = Rc::downgrade($gate);
        let handler = webview2_com::$handler::create(Box::new(move |$from, $args| {
            guarded(&weak, |$g| $body)
        }));
        let mut token = 0;
        // SAFETY: COM retains the typed callback for this view or frame.
        unsafe {
            $view.$method(&handler, &mut token)?;
        }
    }};
}

fn deny_permission(args: &ICoreWebView2PermissionRequestedEventArgs) -> Result<()> {
    // SAFETY: deny both current and future default handling. No persistent
    // permission decision can escape this private profile.
    unsafe {
        args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
        let request = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>()?;
        request.SetSavesInProfile(false)?;
        request.SetHandled(true)
    }
}

fn deny_capture(args: ICoreWebView2ScreenCaptureStartingEventArgs) -> Result<()> {
    // SAFETY: cancel the current request and suppress the default UI.
    unsafe {
        args.SetCancel(true)?;
        args.SetHandled(true)
    }
}

fn complete(args: ICoreWebView2NavigationCompletedEventArgs) -> Result<()> {
    let mut success = BOOL::default();
    // SAFETY: this is a live callback argument and a writable result.
    unsafe {
        args.IsSuccess(&mut success)?;
    }
    if !success.as_bool() {
        return Err(E_FAIL.into());
    }
    Ok(())
}

fn child(gate: &Rc<Guard>, args: ICoreWebView2FrameCreatedEventArgs, depth: u8) -> Result<()> {
    if !gate.accept(|policy| policy.created(depth)) {
        return Err(E_FAIL.into());
    }
    // SAFETY: capture the new frame exclusively for the duration of setup.
    let frame = unsafe { args.Frame()? }.cast::<ICoreWebView2Frame7>()?;
    // The global FrameNavigationStarting handler runs first. This handler
    // only adds restrictions and must never undo a cancellation.
    listen!(
        gate,
        frame,
        add_NavigationStarting,
        FrameNavigationStartingEventHandler,
        |_g, _from, args| {
            let args = need(args)?;
            // SAFETY: apply the depth check to this navigation only.
            unsafe {
                if !frame_uri(depth, &get_string(|out| args.Uri(out))?) {
                    args.SetCancel(true)?;
                    return Err(E_FAIL.into());
                }
            }
            Ok(())
        }
    );
    listen!(
        gate,
        frame,
        add_PermissionRequested,
        FramePermissionRequestedEventHandler,
        |_g, _from, args| {
            let request = need(args)?;
            deny_permission(&request)
        }
    );
    listen!(
        gate,
        frame,
        add_ScreenCaptureStarting,
        FrameScreenCaptureStartingEventHandler,
        |_g, _from, args| { deny_capture(need(args)?) }
    );
    listen!(
        gate,
        frame,
        add_FrameCreated,
        FrameChildFrameCreatedEventHandler,
        |g, _from, args| { child(g, need(args)?, depth + 1) }
    );
    // Never install a WebMessageReceived listener on a child frame.
    Ok(())
}

fn deny_ui(gate: &Rc<Guard>, view: &ICoreWebView2_27) -> Result<()> {
    listen!(
        gate,
        view,
        add_NewWindowRequested,
        NewWindowRequestedEventHandler,
        |_g, _from, args| { unsafe { need(args)?.SetHandled(true) } }
    );
    listen!(
        gate,
        view,
        add_LaunchingExternalUriScheme,
        LaunchingExternalUriSchemeEventHandler,
        |_g, _from, args| { unsafe { need(args)?.SetCancel(true) } }
    );
    listen!(
        gate,
        view,
        add_ScriptDialogOpening,
        ScriptDialogOpeningEventHandler,
        |_g, _from, _args| {
            // A dialog with no Accept call is dismissed.
            Ok(())
        }
    );
    listen!(
        gate,
        view,
        add_ContextMenuRequested,
        ContextMenuRequestedEventHandler,
        |_g, _from, args| { unsafe { need(args)?.SetHandled(true) } }
    );
    listen!(
        gate,
        view,
        add_PermissionRequested,
        PermissionRequestedEventHandler,
        |_g, _from, args| { deny_permission(&need(args)?) }
    );
    listen!(
        gate,
        view,
        add_ScreenCaptureStarting,
        ScreenCaptureStartingEventHandler,
        |_g, _from, args| { deny_capture(need(args)?) }
    );
    listen!(
        gate,
        view,
        add_BasicAuthenticationRequested,
        BasicAuthenticationRequestedEventHandler,
        |_g, _from, args| { unsafe { need(args)?.SetCancel(true) } }
    );
    listen!(
        gate,
        view,
        add_ClientCertificateRequested,
        ClientCertificateRequestedEventHandler,
        |_g, _from, args| {
            let args = need(args)?;
            unsafe {
                args.SetCancel(true)?;
                args.SetHandled(true)
            }
        }
    );
    listen!(
        gate,
        view,
        add_ServerCertificateErrorDetected,
        ServerCertificateErrorDetectedEventHandler,
        |_g, _from, args| {
            unsafe { need(args)?.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL) }
        }
    );
    listen!(
        gate,
        view,
        add_DownloadStarting,
        DownloadStartingEventHandler,
        |_g, _from, args| {
            let args = need(args)?;
            unsafe {
                args.SetCancel(true)?;
                args.SetHandled(true)
            }
        }
    );
    listen!(
        gate,
        view,
        add_SaveAsUIShowing,
        SaveAsUIShowingEventHandler,
        |_g, _from, args| { unsafe { need(args)?.SetCancel(true) } }
    );
    listen!(
        gate,
        view,
        add_NotificationReceived,
        NotificationReceivedEventHandler,
        |_g, _from, args| { unsafe { need(args)?.SetHandled(true) } }
    );
    listen!(
        gate,
        view,
        add_ContainsFullScreenElementChanged,
        ContainsFullScreenElementChangedEventHandler,
        |_g, _from, _args| { Err(E_FAIL.into()) }
    );
    Ok(())
}

pub(super) fn install(
    view: &ICoreWebView2,
    environment: ICoreWebView2Environment,
    sink: Channel<WindowEvent>,
    stop: Arc<AtomicBool>,
) -> Result<Rc<Guard>> {
    // SAFETY: only compiled-in content is ever sent as a success response.
    let forbidden = unsafe {
        environment.CreateWebResourceResponse(None::<&IStream>,403,w!("Forbidden"),
            w!("Content-Type: text/plain\r\nContent-Security-Policy: default-src 'none'\r\nCache-Control: no-store"))?
    };
    let gate = Rc::new(Guard {
        environment,
        forbidden,
        sink,
        stop,
        policy: Cell::default(),
        delivery: RefCell::default(),
        usage: Cell::new((Instant::now(), 0, 0)),
        failed: Cell::new(false),
        ready: Cell::new(false),
    });
    let view = view.cast::<ICoreWebView2_27>()?;
    deny_ui(&gate, &view)?;
    listen!(
        &gate,
        view,
        add_ProcessFailed,
        ProcessFailedEventHandler,
        |_g, _from, _args| { Err(E_FAIL.into()) }
    );
    listen!(
        &gate,
        view,
        add_WindowCloseRequested,
        WindowCloseRequestedEventHandler,
        |g, _from, _args| {
            g.stop.store(true, Ordering::Release);
            Ok(())
        }
    );
    listen!(
        &gate,
        view,
        add_NavigationStarting,
        NavigationStartingEventHandler,
        |g, _from, args| { g.navigate(need(args)?, true) }
    );
    listen!(
        &gate,
        view,
        add_FrameNavigationStarting,
        NavigationStartingEventHandler,
        |g, _from, args| { g.navigate(need(args)?, false) }
    );
    listen!(
        &gate,
        view,
        add_NavigationCompleted,
        NavigationCompletedEventHandler,
        |_g, _from, args| { complete(need(args)?) }
    );
    listen!(
        &gate,
        view,
        add_FrameNavigationCompleted,
        NavigationCompletedEventHandler,
        |_g, _from, args| { complete(need(args)?) }
    );
    listen!(
        &gate,
        view,
        add_SourceChanged,
        SourceChangedEventHandler,
        |_g, from, _args| {
            let sender = need(from)?;
            let current = get_string(|out| unsafe { sender.Source(out) })?;
            if current != HOST_URL {
                return Err(E_FAIL.into());
            }
            Ok(())
        }
    );
    listen!(
        &gate,
        view,
        add_FrameCreated,
        FrameCreatedEventHandler,
        |g, _from, args| { child(g, need(args)?, 1) }
    );
    listen!(
        &gate,
        view,
        add_WebResourceRequested,
        WebResourceRequestedEventHandler,
        |g, _from, args| { g.resource(need(args)?) }
    );
    // SAFETY: use the newer all-source filter, including workers and iframe
    // documents. The legacy filter is not a safe fallback.
    unsafe {
        view.AddWebResourceRequestedFilterWithRequestSourceKinds(
            w!("*"),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
        )?;
    }
    listen!(
        &gate,
        view,
        add_WebMessageReceived,
        WebMessageReceivedEventHandler,
        |g, from, args| { g.message(need(from)?, need(args)?) }
    );
    Ok(gate)
}
