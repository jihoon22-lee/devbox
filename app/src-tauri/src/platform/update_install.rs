//! Native installation orchestration; irreversible authorization stays under Rust locks.
use super::{
    capture::Capture,
    connection::Connection,
    native_activity::Activity,
    quit::{self, QuitState},
    update::Updates,
    update_runner::{self, Prepared},
};
use crate::core::update::{
    InstallSummary, Snapshot, UpdateError,
    runner::{Binding, files::valid_keep_distro},
};
use tauri::{AppHandle, Manager, State};
#[tauri::command]
pub fn update_install_summary(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, Updates>,
    generation: u64,
) -> Result<InstallSummary, UpdateError> {
    super::preferences::main_only(&window).map_err(|_| UpdateError::StaleOperation)?;
    let lifecycle = app.state::<QuitState>();
    let quit = lifecycle.state.lock().expect("quit state");
    let (native, epoch) = app.state::<Activity>().refresh();
    let mut summary = state
        .inner()
        .0
        .install_summary(generation, native, epoch, quit.epoch());
    if state.inner().startup_ack_running() && summary.blocked.is_none() {
        summary.confirmation_id = None;
        summary.blocked = Some(crate::core::update::InstallBlock::Busy);
    }
    Ok(summary)
}
#[tauri::command]
pub fn update_install_confirm(
    app: AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, Updates>,
    generation: u64,
    confirmation_id: u64,
) -> Result<Snapshot, UpdateError> {
    super::preferences::main_only(&window).map_err(|_| UpdateError::StaleOperation)?;
    if state.inner().startup_ack_running() {
        return Err(UpdateError::StaleOperation);
    }
    let lifecycle = app.state::<QuitState>();
    let quit = lifecycle.state.lock().expect("quit state");
    if quit.sealed() {
        return Err(UpdateError::StaleOperation);
    }
    let (native, epoch) = app.state::<Activity>().refresh();
    let work =
        state
            .inner()
            .0
            .begin_install(generation, confirmation_id, native, epoch, quit.epoch())?;
    let relaunch_visible =
        Some(window.is_visible().unwrap_or(true) && !window.is_minimized().unwrap_or(false));
    let snapshot = state.inner().0.snapshot();
    drop(quit);
    let service = state.inner().0.clone();
    tauri::async_runtime::spawn(async move {
        let generation = work.generation;
        let round = match quit::begin(&app) {
            Ok(round) => round,
            Err(_) => {
                service.install_aborted(generation, UpdateError::QuitRejected);
                return;
            }
        };
        let source = match work.proof.sealed_source() {
            Ok(source) => source,
            Err(error) => {
                quit::abort(&app, round);
                service.install_aborted(generation, error);
                return;
            }
        };
        let binding = Binding {
            operation: generation,
            update_generation: generation,
            quit_generation: round,
            target_version: work.version,
            fixture_install: work.fixture_install,
        };
        // The runner holds this distro's WSL connection while the app is closed. Without a
        // ready connection or with an odd name it holds none; the update still runs.
        let keep_distro = app
            .state::<Connection>()
            .state()
            .ready_distro()
            .ok()
            .filter(|name| valid_keep_distro(name))
            .map(str::to_owned);
        let preparation = update_runner::prepare(
            &app,
            binding,
            keep_distro,
            relaunch_visible,
            source,
            work.token.clone(),
        );
        tokio::pin!(preparation);
        let mut timed_out = false;
        let result = tokio::select! {
            result = &mut preparation => result,
            _ = tokio::time::sleep(std::time::Duration::from_secs(30)) => {
                timed_out = true;
                work.token.cancel();
                service.install_quarantined(generation);
                app.state::<QuitState>().state.lock().expect("quit state").hold();
                // A blocked filesystem call cannot be killed safely. Retain this one worker,
                // expose unknown cleanup, and admit no replacement until its result is known.
                preparation.await
            }
        };
        let prepared = match result {
            Ok(prepared) => prepared,
            Err(failed) => {
                if let Some(quarantine) = failed.quarantine {
                    service.install_quarantined(generation);
                    if !disarm(&app, round, *quarantine).await {
                        return;
                    }
                }
                quit::abort(&app, round);
                let error = if timed_out
                    || failed.error == crate::core::update::runner::RunnerError::Timeout
                {
                    UpdateError::Timeout
                } else if work.token.is_cancelled()
                    || failed.error == crate::core::update::runner::RunnerError::Cancelled
                {
                    UpdateError::Cancelled
                } else {
                    UpdateError::Runner
                };
                service.install_aborted(generation, error);
                return;
            }
        };
        // The runner has its frozen copy. Keep only Service's retry proof until commit,
        // so successful commit can clean the download before Tauri's process::exit.
        drop(work.proof);
        if quit::prepare_round(&app, round, &work.token).await.is_err() {
            service.install_quarantined(generation);
            if !disarm(&app, round, prepared).await {
                return;
            }
            quit::abort(&app, round);
            service.install_aborted(
                generation,
                if timed_out {
                    UpdateError::Timeout
                } else if work.token.is_cancelled() {
                    UpdateError::Cancelled
                } else {
                    UpdateError::QuitRejected
                },
            );
            return;
        }
        // Perform the full SHA-256 revalidation off the UI thread right before entering the
        // UI commit fence so the UI thread only performs O(1) handle identity verification.
        let prepared = std::sync::Arc::new(std::sync::Mutex::new(Some(prepared)));
        let check_prepared = prepared.clone();
        let check_token = work.token.clone();
        let revalidated = tokio::task::spawn_blocking(move || {
            check_prepared
                .lock()
                .expect("install runner")
                .as_ref()
                .ok_or(crate::core::update::runner::RunnerError::InvalidBinding)?
                .revalidate(&check_token)
        })
        .await;
        if !matches!(revalidated, Ok(Ok(()))) {
            let error = if timed_out {
                UpdateError::Timeout
            } else {
                match revalidated {
                    Ok(Err(crate::core::update::runner::RunnerError::Cancelled)) => {
                        UpdateError::Cancelled
                    }
                    _ if work.token.is_cancelled() => UpdateError::Cancelled,
                    _ => UpdateError::Runner,
                }
            };
            let runner = prepared.lock().expect("install runner").take();
            if let Some(runner) = runner {
                service.install_quarantined(generation);
                if !disarm(&app, round, runner).await {
                    return;
                }
            }
            quit::abort(&app, round);
            service.install_aborted(generation, error);
            return;
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        // Retain abort authority even when UI scheduling or delivery fails.
        let ui_prepared = prepared.clone();
        let ui = app.clone();
        let ui_service = service.clone();
        let scheduled = app.run_on_main_thread(move || {
            let lifecycle = ui.state::<QuitState>();
            let mut quit = lifecycle.state.lock().expect("quit state");
            let native = ui.state::<Activity>().refresh();
            let result = ui_service.commit_after_quit(
                &mut quit,
                crate::core::update::CommitFence {
                    generation,
                    round,
                    labels: &quit::labels(&ui),
                    native,
                    expected_native_epoch: epoch,
                    capture_draft: ui.state::<Capture>().has_draft(),
                },
                || {
                    ui_prepared
                        .lock()
                        .expect("install runner")
                        .as_mut()
                        .ok_or(UpdateError::Runner)?
                        .commit()
                        .map_err(|_| UpdateError::Runner)
                },
            );
            drop(quit);
            if result.is_ok() {
                ui.exit(0);
            }
            let _ = tx.send(result);
        });
        let result = if scheduled.is_ok() {
            rx.await.unwrap_or(Err(UpdateError::Runner))
        } else {
            Err(UpdateError::Runner)
        };
        if let Err(error) = result {
            if service.installation_committed(generation) {
                return;
            }
            let runner = prepared.lock().expect("install runner").take();
            if let Some(runner) = runner {
                service.install_quarantined(generation);
                if !disarm(&app, round, runner).await {
                    return;
                }
            }
            quit::abort(&app, round);
            service.install_aborted(generation, error);
        }
        // Service retains the original retry proof until commit or a later explicit operation.
    });
    Ok(snapshot)
}
const DISARM_ATTEMPTS: usize = 5;
/// Bounded runner disarm. Returns `true` only after runner termination is proven; otherwise
/// retains the `Prepared` handle in session quarantine while `QuitState::hold()` stays active.
async fn disarm(app: &AppHandle, round: u64, mut runner: Prepared) -> bool {
    static QUARANTINE: std::sync::Mutex<Vec<Prepared>> = std::sync::Mutex::new(Vec::new());
    app.state::<QuitState>()
        .state
        .lock()
        .expect("quit state")
        .hold();
    // No commit was issued. Existing documents can resume while admission remains held.
    quit::resume_documents(app, round);
    for attempt in 0..DISARM_ATTEMPTS {
        if matches!(runner.abort().await, Ok(true)) {
            return true;
        }
        if attempt + 1 < DISARM_ATTEMPTS {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    }
    QUARANTINE
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .push(runner);
    false
}
