//! A raw WebView2 controller, independent of Tauri's webviews and IPC.
use super::{
    WindowEvent,
    events::{self, Guard},
    native::Frame,
    profile::Profile,
};
use crate::core::mcp_document::HOST_URL;
use std::{rc::Rc, sync::mpsc};
use tauri::ipc::Channel;
use webview2_com::{
    CallDevToolsProtocolMethodCompletedHandler, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    Microsoft::Web::WebView2::Win32::*,
};
use windows::{
    Win32::Foundation::E_FAIL,
    core::{BOOL, Error, HSTRING, Interface, PCWSTR, Result, w},
};

struct Controller(ICoreWebView2Controller);

impl Drop for Controller {
    fn drop(&mut self) {
        // SAFETY: always close on the creating STA, including setup failures.
        unsafe {
            let _ = self.0.Close();
        }
    }
}

fn environment(frame: &Frame, profile: &mut Profile) -> Result<ICoreWebView2Environment> {
    let directory = profile.prepare()?;
    let config = CoreWebView2EnvironmentOptions::default();
    let (tx, rx) = mpsc::channel();
    let callback =
        CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |status, env| {
            let _ = tx.send(status.and_then(|()| env.ok_or_else(|| Error::from(E_FAIL))));
            Ok(())
        }));
    // SAFETY: options are private to this thread, configured before their
    // first COM use. The loader retains the callback through completion.
    unsafe {
        config.set_exclusive_user_data_folder_access(true);
        config.set_allow_single_sign_on_using_os_primary_account(false);
        config.set_are_browser_extensions_enabled(false);
        config.set_release_channels(COREWEBVIEW2_RELEASE_CHANNELS_STABLE);
        let config: ICoreWebView2EnvironmentOptions = config.into();
        CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &directory, &config, &callback)?;
        profile.requested();
    }
    let env = frame.wait(rx)?;
    profile.confirm(&env)?;
    Ok(env)
}

fn controller(frame: &Frame, env: &ICoreWebView2Environment) -> Result<Controller> {
    let (tx, rx) = mpsc::channel();
    let callback =
        CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |status, created| {
            let _ = tx.send(
                status.and_then(|()| created.map(Controller).ok_or_else(|| Error::from(E_FAIL))),
            );
            Ok(())
        }));
    // SAFETY: this is the apartment on which the environment and HWND live.
    unsafe {
        let env = env.cast::<ICoreWebView2Environment10>()?;
        let options = env.CreateCoreWebView2ControllerOptions()?;
        options.SetIsInPrivateModeEnabled(true)?;
        env.CreateCoreWebView2ControllerWithOptions(frame.hwnd, &options, &callback)?;
    }
    frame.wait(rx)
}

fn restrict(controller: &ICoreWebView2Controller, view: &ICoreWebView2) -> Result<()> {
    // SAFETY: synchronous property changes on this new STA controller before
    // any document can load. Missing features fail closed.
    unsafe {
        let mut private = BOOL::default();
        view.cast::<ICoreWebView2_13>()?
            .Profile()?
            .IsInPrivateModeEnabled(&mut private)?;
        if !private.as_bool() {
            return Err(E_FAIL.into());
        }
        controller
            .cast::<ICoreWebView2Controller4>()?
            .SetAllowExternalDrop(false)?;
        view.cast::<ICoreWebView2_8>()?.SetIsMuted(true)?;
        let settings = view.Settings()?.cast::<ICoreWebView2Settings9>()?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetAreBrowserAcceleratorKeysEnabled(false)?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings.SetAreDefaultScriptDialogsEnabled(false)?;
        settings.SetIsBuiltInErrorPageEnabled(false)?;
        settings.SetIsNonClientRegionSupportEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        settings.SetIsZoomControlEnabled(false)?;
        settings.SetIsPinchZoomEnabled(false)?;
        settings.SetIsSwipeNavigationEnabled(false)?;
        settings.SetIsPasswordAutosaveEnabled(false)?;
        settings.SetIsGeneralAutofillEnabled(false)?;
        settings.SetIsWebMessageEnabled(true)?;
    }
    Ok(())
}

fn cancel_file_chooser(frame: &Frame, view: &ICoreWebView2) -> Result<()> {
    // The only native CDP call. Neither its name nor its parameters can
    // originate in a message. Older runtimes used the boolean form.
    for parameters in [
        r#"{"enabled":true,"mode":"cancel"}"#,
        r#"{"enabled":true,"cancel":true}"#,
    ] {
        let (tx, rx) = mpsc::channel();
        let callback =
            CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |status, reply| {
                let result = if status.is_err() {
                    Ok(false)
                } else if serde_json::from_str::<serde_json::Value>(&reply)
                    .is_ok_and(|value| value.as_object().is_some_and(|object| object.is_empty()))
                {
                    Ok(true)
                } else {
                    Err(Error::from(E_FAIL))
                };
                let _ = tx.send(result);
                Ok(())
            }));
        // SAFETY: the strings are fixed and the completion runs on this STA.
        unsafe {
            view.CallDevToolsProtocolMethod(
                w!("Page.setInterceptFileChooserDialog"),
                &HSTRING::from(parameters),
                &callback,
            )?;
        }
        if frame.wait(rx)? {
            return Ok(());
        }
    }
    Err(E_FAIL.into())
}

pub(super) struct Browser {
    controller: Controller,
    view: ICoreWebView2,
    guard: Rc<Guard>,
}

impl Browser {
    pub(super) fn new(
        frame: &Frame,
        profile: &mut Profile,
        sink: Channel<WindowEvent>,
    ) -> Result<Self> {
        let env = environment(frame, profile)?;
        let controller = controller(frame, &env)?;
        // SAFETY: the parent controller remains live for every access.
        let view = unsafe { controller.0.CoreWebView2()? };
        profile.track(&view)?;
        restrict(&controller.0, &view)?;
        let guard = events::install(&view, env, sink, frame.stop.clone())?;
        cancel_file_chooser(frame, &view)?;
        if guard.failed.get() {
            return Err(E_FAIL.into());
        }
        // SAFETY: navigation and resource interception are armed before the
        // first navigation, to one compiled-in URL on the isolated origin.
        unsafe {
            view.Navigate(&HSTRING::from(HOST_URL))?;
        }
        Ok(Self {
            controller,
            view,
            guard,
        })
    }

    pub(super) fn controller(&self) -> &ICoreWebView2Controller {
        &self.controller.0
    }

    pub(super) fn failed(&self) -> bool {
        self.guard.failed.get()
            || self
                .guard
                .delivery
                .borrow()
                .expired(std::time::Instant::now())
    }
    pub(super) fn ack(&self, sequence: u32) -> Result<()> {
        if !self.guard.delivery.borrow_mut().ack(sequence) {
            return Err(E_FAIL.into());
        }
        Ok(())
    }

    pub(super) fn ready(&self) -> bool {
        self.guard.ready.get()
    }

    pub(super) fn send(&self, json: &str) -> Result<()> {
        if self.failed() || !self.ready() || !self.guard.trusted(&self.view, HOST_URL)? {
            return Err(E_FAIL.into());
        }
        // SAFETY: only validated JSON is sent, via the top-frame channel.
        unsafe { self.view.PostWebMessageAsJson(&HSTRING::from(json)) }
    }
}
