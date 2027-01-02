mod core;
#[cfg(windows)]
mod platform;
#[cfg(windows)]
use crate::core::{paint_trace::StartPhase, presence::Signal};
#[cfg(windows)]
use platform::{connection, paint_trace::start_phase, window};
#[cfg(windows)]
use tauri::Manager;
#[cfg(all(windows, debug_assertions))]
use tauri_plugin_deep_link::DeepLinkExt;

#[cfg(windows)]
fn app_invocations<F>(
    commands: F,
) -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static
where
    F: Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static,
{
    move |call| {
        if !core::mcp_document::caller_allowed(
            call.message.webview_ref().label(),
            call.message.command(),
        ) {
            call.resolver
                .reject("이 창에서는 사용할 수 없는 명령입니다.");
            return true;
        }
        commands(call)
    }
}

pub fn run() {
    // SC2 cold start begins here; OS loader time before Rust `main` is excluded.
    #[cfg(windows)]
    let started = std::time::Instant::now();
    // This path deliberately precedes Tauri/WebView2 initialization.
    if std::env::args_os().any(|arg| arg == "--self-check") {
        std::process::exit(core::self_check::run());
    }
    #[cfg(windows)]
    if let Some(code) = platform::update_runner::entry() {
        std::process::exit(code);
    }
    #[cfg(windows)]
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if !platform::notify::handle_arguments(app, &args, true)
                && !args.iter().any(|arg| arg == "--minimized")
            {
                window::focus_main(app);
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_deep_link::init())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .app_name(core::channel::CHANNEL.config().identifier)
                .arg("--minimized")
                .build(),
        )
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(platform::shortcuts::pressed)
                .build(),
        )
        .manage(platform::notify::Notifications::default())
        .manage(platform::shortcuts::Shortcuts::default())
        .manage(platform::intents::Intents::default())
        .manage(platform::quit::QuitState::default())
        .manage(platform::native_activity::Activity::default())
        .manage(connection::Connection::default())
        .manage(platform::activity::Activity::default())
        .manage(platform::capture::Capture::default())
        .manage(platform::paint_trace::PaintTrace::new(started))
        .manage(platform::presence::Presence::default())
        .manage(platform::mcp_window::Windows::default())
        .invoke_handler(app_invocations(tauri::generate_handler![
            platform::mcp_window::mcp_window_open,
            platform::mcp_window::mcp_window_action,
            connection::gate_status,
            connection::gate_retry,
            connection::rpc_attach,
            connection::rpc_status,
            connection::rpc_send,
            connection::rpc_detach,
            platform::supervisor::daemon_log_tail,
            platform::external::open_external,
            platform::install::install_windows_tool,
            platform::deploy::redeploy_wsl,
            platform::wsl_cleanup::cleanup_wsl,
            platform::external::open_file_location,
            platform::external_editor::open_external_editor,
            platform::notify::notify_attention,
            platform::notify::set_badge,
            platform::notify::pending_navigation,
            platform::notify::acknowledge_navigation,
            platform::preferences::app_preferences,
            platform::preferences::set_autostart,
            platform::preferences::mark_autostart_asked,
            platform::shortcuts::shortcut_status,
            platform::shortcuts::configure_shortcuts,
            platform::intents::app_intents_ready,
            platform::intents::app_intents_not_ready,
            platform::intents::hide_main,
            platform::quit::quit_app,
            platform::quit::quit_window_ready,
            platform::quit::quit_window_not_ready,
            platform::quit::quit_prepared,
            platform::activity::activity_state,
            platform::activity::activity_set,
            platform::activity::activity_configure,
            platform::activity::activity_drain,
            platform::activity::activity_ack,
            platform::capture::capture_hide,
            platform::capture::capture_ready,
            platform::capture::capture_draft,
            platform::capture::capture_has_draft,
            platform::capture::capture_open,
            platform::paint_trace::palette_painted,
            platform::paint_trace::first_data_painted,
            platform::paint_trace::startup_timings,
            platform::activity::activity_tray,
            platform::update::update_status,
            platform::update::update_check,
            platform::update::update_download,
            platform::update::update_cancel,
            platform::update_install::update_install_summary,
            platform::update_install::update_install_confirm,
            platform::popout::popout_create,
            platform::popout::agent_popout_close,
            platform::popout::popout_set_title,
            platform::presence::window_shown
        ]))
        .setup(|app| {
            #[cfg(devbox_update_fixture)]
            platform::draft_input::register(app.handle())?;
            #[cfg(debug_assertions)]
            app.deep_link().register_all()?;
            let config = app
                .config()
                .app
                .windows
                .iter()
                .find(|config| config.label == "main")
                .ok_or_else(|| std::io::Error::other("missing main window configuration"))?;
            let main = tauri::WebviewWindowBuilder::from_config(app.handle(), config)?;
            if let Err(error) = platform::tray::initialize(app.handle()) {
                eprintln!("Cannot create tray; closing main will exit: {error}");
            }
            platform::shortcuts::initialize(app.handle());
            platform::activity::initialize(app.handle());
            let reveal_after_update = platform::update::initialize(app.handle());
            // WSL can start while the main WebView is created. A late renderer reads
            // gate_status after subscribing. A setup error cancels the supervisor.
            let startup = connection::start(app.handle().clone());
            start_phase(StartPhase::MainBuildStart);
            main.build()?;
            start_phase(StartPhase::MainBuildEnd);
            let focus = platform::notify::handle_arguments(
                app.handle(),
                &std::env::args().collect::<Vec<_>>(),
                false,
            );
            let minimized =
                std::env::args_os().any(|arg| arg == "--minimized") && !reveal_after_update;
            window::configure_main(app.handle(), focus, minimized)?;
            platform::capture::preload(app.handle());
            startup.disarm();
            Ok(())
        })
        .on_page_load(|webview, load| {
            if webview.label() == "main"
                && matches!(load.event(), tauri::webview::PageLoadEvent::Started)
            {
                platform::mcp_window::hide_main(webview.app_handle());
            }
        })
        .on_window_event(|window, event| {
            platform::presence::window_event(window, event);
            // Keep note buffers alive even before the renderer's listener is ready.
            // Its explicit destroy happens only after the latest save has completed.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && (window.label().starts_with("popout-note-")
                    || window.label().starts_with("popout-code-"))
            {
                api.prevent_close();
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.label() == platform::capture::LABEL
            {
                api.prevent_close();
                if window.hide().is_ok() {
                    platform::presence::report(window.app_handle(), window.label(), Signal::Hidden);
                }
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
            {
                api.prevent_close();
                if platform::tray::available(window.app_handle(), window.label()) {
                    match window.hide() {
                        Ok(()) => {
                            platform::mcp_window::hide_main(window.app_handle());
                            platform::presence::report(
                                window.app_handle(),
                                window.label(),
                                Signal::Hidden,
                            );
                            platform::tray::show_notice(window.app_handle());
                        }
                        Err(error) => eprintln!("Cannot hide main window: {error}"),
                    }
                } else {
                    platform::intents::dispatch(
                        window.app_handle(),
                        core::intents::AppIntent::Quit,
                    );
                }
            }
            if let tauri::WindowEvent::Destroyed = event {
                platform::quit::destroyed(window.app_handle(), window.label());
                if window.label() == "main" {
                    platform::mcp_window::shutdown(window.app_handle());
                    platform::intents::disconnect(window.app_handle());
                }
                window
                    .app_handle()
                    .state::<connection::Connection>()
                    .detach_window(window.app_handle(), window.label());
            }
        })
        .build(tauri::generate_context!())
        .expect("devbox app failed to start")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                platform::mcp_window::shutdown(app);
                platform::paint_trace::finish();
            } else if let tauri::RunEvent::ExitRequested { api, .. } = event {
                if !platform::quit::approved(app) {
                    api.prevent_exit();
                    platform::intents::dispatch(app, core::intents::AppIntent::Quit);
                } else if app
                    .state::<connection::Connection>()
                    .begin_exit(app.clone())
                {
                    api.prevent_exit();
                }
            }
        });
    #[cfg(not(windows))]
    {
        eprintln!("The Devbox desktop app requires Windows.");
        std::process::exit(1);
    }
}
