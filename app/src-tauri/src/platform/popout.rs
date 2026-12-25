use crate::core::{
    connection::IpcError,
    popout::{
        Kind, allows_agent_close, allows_popout_create, allows_popout_title, sanitize_popout_title,
    },
};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
#[tauri::command]
pub fn agent_popout_close(window: WebviewWindow) -> Result<(), IpcError> {
    if !allows_agent_close(window.label()) {
        return Err(IpcError::new("이 창에서는 작업 창을 닫을 수 없습니다"));
    }
    window
        .close()
        .map_err(|_| IpcError::new("작업 창을 닫지 못했습니다"))
}

#[tauri::command]
pub fn popout_set_title(window: WebviewWindow, title: String) -> Result<(), IpcError> {
    if !allows_popout_title(window.label()) {
        return Err(IpcError::new("이 창의 제목은 변경할 수 없습니다"));
    }
    let clean = sanitize_popout_title(&title);
    window
        .set_title(&clean)
        .map_err(|_| IpcError::new("창 제목을 변경하지 못했습니다"))
}
#[tauri::command]
pub async fn popout_create(
    app: AppHandle,
    window: WebviewWindow,
    kind: Kind,
    id: Option<String>,
) -> Result<String, IpcError> {
    if !allows_popout_create(window.label(), &kind) {
        return Err(IpcError::new("이 창에서는 해당 팝아웃 창을 열 수 없습니다"));
    }
    let (label, path) = kind
        .target(id.as_deref())
        .ok_or_else(|| IpcError::new("창 대상을 확인하세요"))?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let ui = app.clone();
    app.run_on_main_thread(move || {
        let result = super::quit::window_admission(&ui, || {
            let window = match ui.get_webview_window(&label) {
                Some(window) => {
                    // A hidden popout is still initializing or queued for destruction.
                    // Never reveal it or bypass the close protocol on an existing editor.
                    if !window.is_visible()? {
                        return Err(std::io::Error::other("popout is not ready").into());
                    }
                    window
                }
                None => {
                    let window =
                        WebviewWindowBuilder::new(&ui, &label, WebviewUrl::App(path.into()))
                            .title("Devbox")
                            .inner_size(1000.0, 700.0)
                            .min_inner_size(480.0, 320.0)
                            .visible(false)
                            .disable_drag_drop_handler()
                            .build()?;
                    if let Err(error) = super::window::reveal_new_popout(&window) {
                        if matches!(window.is_visible(), Ok(false)) {
                            window.destroy()?;
                        }
                        return Err(error);
                    }
                    window
                }
            };
            super::window::focus_window(&window)?;
            Ok(label)
        })
        .map_err(|_| IpcError::new("앱 종료를 준비 중이거나 창을 열 수 없습니다"));
        let _ = tx.send(result);
    })
    .map_err(|_| IpcError::new("창을 열 수 없습니다"))?;
    rx.await.map_err(|_| IpcError::new("창을 열 수 없습니다"))?
}
