use crate::core::{connection::IpcError, preferences, settings};
use serde::Serialize;
use std::path::PathBuf;
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_autostart::ManagerExt;

pub fn settings_path(app: &AppHandle) -> Result<PathBuf, IpcError> {
    app.path()
        .app_local_data_dir()
        .map(|path| path.join("settings.json"))
        .map_err(|_| {
            IpcError::new(
                "설정 폴더를 찾지 못했습니다. Windows 사용자 계정의 앱 데이터 폴더를 확인하세요.",
            )
        })
}
pub fn main_only(window: &WebviewWindow) -> Result<(), IpcError> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err(IpcError::new("메인 창에서만 변경할 수 있습니다"))
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppPreferences {
    autostart_asked: bool,
    autostart: bool,
    tray_notice_shown: bool,
}
impl From<&settings::Settings> for AppPreferences {
    fn from(value: &settings::Settings) -> Self {
        Self {
            autostart_asked: value.autostart_asked,
            autostart: value.autostart,
            tray_notice_shown: value.tray_notice_shown,
        }
    }
}
#[tauri::command]
pub fn app_preferences(app: AppHandle, window: WebviewWindow) -> Result<AppPreferences, IpcError> {
    main_only(&window)?;
    let settings = settings::load_with_guidance(&settings_path(&app)?)
        .map_err(|error| IpcError::new(error.to_string()))?;
    let mut preferences = AppPreferences::from(&settings);
    preferences.autostart = app
        .autolaunch()
        .is_enabled()
        .map_err(|_| IpcError::new(preferences::READ_FAILED))?;
    Ok(preferences)
}
#[tauri::command]
pub fn set_autostart(
    app: AppHandle,
    window: WebviewWindow,
    enabled: bool,
    first_run: bool,
) -> Result<AppPreferences, IpcError> {
    main_only(&window)?;
    let path = settings_path(&app)?;
    settings::with_settings(&path, |settings| {
        // Query only after reading valid settings; plugin setup never enables registration.
        let manager = app.autolaunch();
        let current = manager
            .is_enabled()
            .map_err(|_| std::io::Error::other(preferences::READ_FAILED))?;
        preferences::change_autostart(
            settings,
            current,
            enabled,
            first_run,
            |value| {
                if value {
                    manager.enable()
                } else {
                    manager.disable()
                }
                .map_err(std::io::Error::other)
            },
            |settings| settings::save(&path, settings),
        )?;
        Ok(AppPreferences::from(&*settings))
    })
    .map_err(|error| IpcError::new(error.to_string()))
}
/// [나중에] on the first-run dialog. Only the settings file changes: this never asks the OS about
/// autostart, let alone changes it, so a choice made in Windows meanwhile is left alone.
#[tauri::command]
pub fn mark_autostart_asked(app: AppHandle, window: WebviewWindow) -> Result<(), IpcError> {
    main_only(&window)?;
    let path = settings_path(&app)?;
    settings::with_settings(&path, |settings| {
        preferences::mark_asked(settings, |settings| settings::save(&path, settings))
    })
    .map_err(|error| IpcError::new(error.to_string()))
}
