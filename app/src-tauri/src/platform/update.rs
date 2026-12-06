//! Tauri wiring only. The shared core owns work, snapshots and verified files.
use crate::core::{
    channel::CHANNEL,
    update::{Service, Snapshot, UpdateError},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, State};
pub struct Updates(pub Arc<Service>, Mutex<bool>, Arc<AtomicBool>);
impl Updates {
    /// True while startup async acknowledgment is inspecting/removing a prior terminal runner stage.
    /// New installations wait until this clears so `runner_recovery::entries()` cannot race with a
    /// freshly created `install-*` stage.
    pub(crate) fn startup_ack_running(&self) -> bool {
        self.2.load(Ordering::Acquire)
    }
}

pub fn initialize(app: &AppHandle) -> bool {
    let root = app
        .path()
        .app_local_data_dir()
        .ok()
        .map(|path| path.join("updates"));
    let publish = {
        let app = app.clone();
        move |snapshot| {
            let _ = app.emit("devbox://update", snapshot);
        }
    };
    let service = Service::new(CHANNEL, env!("CARGO_PKG_VERSION"), root.clone(), publish);
    #[cfg(devbox_update_fixture)]
    let service = {
        if let Some(path) = std::env::var_os("DEVBOX_UPDATE_FIXTURE") {
            let fixture = crate::core::update::fixture::Fixture::open(
                std::path::Path::new(&path),
                env!("DEVBOX_UPDATE_FIXTURE_SOURCE"),
            );
            match fixture.and_then(|fixture| {
                let app = app.clone();
                Service::fixture(CHANNEL, root, fixture, move |snapshot| {
                    let _ = app.emit("devbox://update", snapshot);
                })
            }) {
                Ok(fixture) => fixture,
                Err(_) => {
                    eprintln!("Invalid accept update fixture");
                    service
                }
            }
        } else {
            service
        }
    };
    // The single-instance plugin has already exited any second process, and no update work has
    // started: downloads left by an earlier direct process exit have no live owner.
    let _ = service.sweep_stale_downloads();
    // Inspect only owned runner stages before automatic discovery can obscure recovery.
    use super::update_runner::RecoveryOutcome;
    let mut pending_recovery = false;
    let mut reveal_after_update = false;
    let mut async_ack = false;
    match super::update_runner::inspect(app) {
        Ok(recovery) => {
            reveal_after_update = recovery.should_reveal_on_start();
            let error = match recovery.outcome {
                RecoveryOutcome::InstallFailed => Some(UpdateError::InstallFailed),
                RecoveryOutcome::RelaunchFailed => Some(UpdateError::RelaunchFailed),
                RecoveryOutcome::UnknownBusy => Some(UpdateError::RecoveryRequired),
                RecoveryOutcome::None | RecoveryOutcome::Success | RecoveryOutcome::Cancelled => {
                    None
                }
            };
            if let Some(error) = error {
                service.recovered_install(
                    error,
                    matches!(recovery.outcome, RecoveryOutcome::UnknownBusy),
                );
            }
            if matches!(
                recovery.outcome,
                RecoveryOutcome::InstallFailed | RecoveryOutcome::RelaunchFailed
            ) {
                pending_recovery = true;
            } else if matches!(
                recovery.outcome,
                RecoveryOutcome::Success | RecoveryOutcome::Cancelled
            ) {
                async_ack = true;
            }
        }
        Err(_) => service.recovered_install(UpdateError::RecoveryRequired, true),
    }
    let startup_ack = Arc::new(AtomicBool::new(async_ack));
    app.manage(Updates(
        service.clone(),
        Mutex::new(pending_recovery),
        startup_ack.clone(),
    ));
    if async_ack {
        let ack_app = app.clone();
        let ack_service = service.clone();
        tauri::async_runtime::spawn(async move {
            acknowledge_terminal_async(ack_app, ack_service, startup_ack).await;
        });
    }
    tauri::async_runtime::spawn(service.clone().run());
    // This lifetime belongs to Rust setup, independent of any renderer or daemon connection.
    tauri::async_runtime::spawn(async move {
        loop {
            let _ = service.check(true);
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
    reveal_after_update
}

async fn acknowledge_terminal_async(
    app: AppHandle,
    service: Arc<Service>,
    startup_ack: Arc<AtomicBool>,
) {
    struct ClearOnDrop(Arc<AtomicBool>);
    impl Drop for ClearOnDrop {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Release);
        }
    }
    let _clear = ClearOnDrop(startup_ack);
    use super::update_runner::RecoveryOutcome;
    // The relaunched app may start milliseconds before the terminal runner process exits, and
    // acknowledge() hashes staged binaries before deleting them. Run it off the UI thread with
    // bounded retry (15 waits per stage, up to 64 stages matching `entries()`) so startup never
    // blocks or spuriously enters RecoveryRequired.
    let mut retries = 0_u8;
    let mut acked_stages = 0_u8;
    loop {
        let inspect_app = app.clone();
        let inspected =
            tokio::task::spawn_blocking(move || super::update_runner::inspect(&inspect_app)).await;
        match inspected {
            Ok(Ok(recovery)) => match recovery.outcome {
                RecoveryOutcome::None => return,
                RecoveryOutcome::Success | RecoveryOutcome::Cancelled => {
                    if let Some(operation) = recovery.operation {
                        let ack_app = app.clone();
                        let acked = tokio::task::spawn_blocking(move || {
                            super::update_runner::acknowledge(&ack_app, operation)
                        })
                        .await;
                        if matches!(acked, Ok(Ok(()))) {
                            acked_stages += 1;
                            retries = 0;
                            if acked_stages >= 64 {
                                service.recovered_install(UpdateError::RecoveryRequired, true);
                                return;
                            }
                            continue;
                        }
                    }
                    retries += 1;
                    if retries < 15 {
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        continue;
                    }
                    service.recovered_install(UpdateError::RecoveryRequired, true);
                    return;
                }
                RecoveryOutcome::InstallFailed | RecoveryOutcome::RelaunchFailed => return,
                RecoveryOutcome::UnknownBusy => {
                    service.recovered_install(UpdateError::RecoveryRequired, true);
                    return;
                }
            },
            _ => {
                service.recovered_install(UpdateError::RecoveryRequired, true);
                return;
            }
        }
    }
}
#[tauri::command]
pub fn update_status(
    window: tauri::WebviewWindow,
    state: State<'_, Updates>,
) -> Result<Snapshot, UpdateError> {
    super::preferences::main_only(&window).map_err(|_| UpdateError::StaleOperation)?;
    Ok(state.inner().0.snapshot())
}
#[tauri::command]
pub fn update_check(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, Updates>,
) -> Result<Snapshot, UpdateError> {
    super::preferences::main_only(&window).map_err(|_| UpdateError::StaleOperation)?;
    let mut pending = state.inner().1.lock().expect("update recovery");
    if *pending {
        let recovery = match super::update_runner::inspect(&app) {
            Ok(recovery)
                if recovery.outcome != super::update_runner::RecoveryOutcome::UnknownBusy =>
            {
                recovery
            }
            _ => {
                state
                    .inner()
                    .0
                    .recovered_install(UpdateError::RecoveryRequired, true);
                return Ok(state.inner().0.snapshot());
            }
        };
        if let Some(operation) = recovery.operation {
            if super::update_runner::acknowledge(&app, operation).is_err() {
                state
                    .inner()
                    .0
                    .recovered_install(UpdateError::RecoveryRequired, true);
                return Ok(state.inner().0.snapshot());
            }
        } else if recovery.outcome != super::update_runner::RecoveryOutcome::None {
            // A terminal runner is still alive: retain the notice and retry only after exit proof.
            return Ok(state.inner().0.snapshot());
        }
        *pending = false;
    }
    drop(pending);
    state.inner().0.check(false)
}
#[tauri::command]
pub fn update_download(
    window: tauri::WebviewWindow,
    state: State<'_, Updates>,
    generation: u64,
) -> Result<Snapshot, UpdateError> {
    super::preferences::main_only(&window).map_err(|_| UpdateError::StaleOperation)?;
    state.inner().0.download(generation)
}
#[tauri::command]
pub fn update_cancel(
    window: tauri::WebviewWindow,
    state: State<'_, Updates>,
    generation: u64,
) -> Result<Snapshot, UpdateError> {
    super::preferences::main_only(&window).map_err(|_| UpdateError::StaleOperation)?;
    state.inner().0.cancel(generation)
}
