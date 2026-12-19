//! Only the accept build can install this document-start script. No IPC commands or debug listener.
use crate::core::draft_input::binding;

pub(crate) fn register(app: &tauri::AppHandle) -> tauri::Result<()> {
    let mut args = std::env::args_os().skip(1);
    if args.len() != 1
        || app.config().identifier != "io.github.jihoon22lee.devbox.accept"
        || std::env::var_os("DEVBOX_UPDATE_FIXTURE").is_some()
        || std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some()
    {
        return Ok(());
    }
    if let Some(arg) = args.next().and_then(|arg| arg.into_string().ok())
        && let Ok(flags) = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS")
        && let Some(launch) = binding(
            env!("DEVBOX_UPDATE_FIXTURE_SOURCE"),
            &arg,
            &flags,
            std::process::id(),
        )
    {
        let monitor = include_str!("draft_input.js");
        let js = format!(r#";{monitor}("{launch}");"#);
        app.plugin(
            tauri::plugin::Builder::<tauri::Wry>::new("draft-input")
                .js_init_script(js)
                .build(),
        )?;
    }
    Ok(())
}
