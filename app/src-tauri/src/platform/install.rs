use crate::core::{
    connection::IpcError,
    install::{WindowsPackage, winget_arguments},
};
use std::{os::windows::process::CommandExt, process::Command};
#[tauri::command]
pub fn install_windows_tool(
    window: tauri::WebviewWindow,
    package: WindowsPackage,
) -> Result<(), IpcError> {
    super::preferences::main_only(&window)?;
    let exe = devbox_win::sysbin::windows_app_exe("winget.exe").ok_or_else(|| {
        IpcError::new("Windows 설치 창을 열지 못했습니다. winget 설치를 확인해 주세요")
    })?;
    Command::new(exe)
        .args(winget_arguments(package))
        .creation_flags(0x0000_0010)
        .spawn()
        .map_err(|_| {
            IpcError::new("Windows 설치 창을 열지 못했습니다. winget 설치를 확인해 주세요")
        })?;
    Ok(())
}
