use crate::core::{
    deploy::{
        BundledBinary, STARTUP_DOCTOR_ARGS, SetupTrigger, digest, install_script, offer_lazy,
        read_bundled_digest, redeploy_failed, setup_and_doctor_script, setup_args,
        split_setup_doctor_error, startup, startup_script,
    },
    diagnostics::describe,
    paint_trace::StartPhase,
    process::{self, ShellError},
    supervision::PreparationError,
};
use crate::platform::paint_trace::start_phase;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// The first bridge may inherit this WSL process after doctor succeeds.
/// The installer still waits for validated bundle metadata after the probe.
pub async fn launch(
    app: &tauri::AppHandle,
    distro: &str,
    instance: &str,
    trigger: SetupTrigger,
    first_probe: bool,
    cancel: CancellationToken,
    deploying: impl FnOnce(),
) -> Result<Option<startup::ReadyBridge>, PreparationError> {
    let mut cmd = crate::platform::wsl::command(distro);
    let setup_count = setup_args(trigger).len().to_string();
    cmd.args([
        "--exec",
        "env",
        &format!("DEVBOX_INSTANCE={instance}"),
        "sh",
        "-c",
        &startup_script(),
        "sh",
        &setup_count,
    ])
    .args(setup_args(trigger))
    .args(STARTUP_DOCTOR_ARGS);
    // Keep gate_retry available throughout the read-only probe. Acquire
    // before offering the digest and keep the lock through failure cleanup.
    let mut guard = None;
    let result = startup::run(
        cmd,
        trigger,
        first_probe,
        cancel.clone(),
        async || {
            guard = Some(maintenance_wait(cancel.clone()).await?);
            deploying();
            bundled_binary(app)
        },
        start_phase,
    )
    .await;
    drop(guard);
    result
}

/// Explicit redeployment runs the same install and setup scripts separately,
/// without probing the connected distro again.
pub async fn install(
    distro: &str,
    binary: BundledBinary,
    trigger: SetupTrigger,
    cancel: CancellationToken,
) -> Result<(), ShellError> {
    start_phase(StartPhase::BundleHash);
    let mut cmd = crate::platform::wsl::command(distro);
    cmd.args(["--exec", "sh", "-c", &install_script(), "sh", &binary.sha]);
    // Steady-state launches verify the installed binary via fast `stat` (regular file,
    // executable, exact size); redeploys and retries omit size to force full SHA-256.
    if !trigger.forces_restart() {
        cmd.arg(binary.size.to_string());
    }
    let transfer = offer_lazy(cmd, Duration::from_secs(120), cancel, move || {
        binary.into_bytes()
    })
    .await?;
    start_phase(transfer.phase());
    Ok(())
}
pub async fn setup(
    distro: &str,
    instance: &str,
    trigger: SetupTrigger,
    cancel: CancellationToken,
) -> Result<(), ShellError> {
    let mut cmd = crate::platform::wsl::command(distro);
    let setup_count = setup_args(trigger).len().to_string();
    cmd.args([
        "--exec",
        "env",
        &format!("DEVBOX_INSTANCE={instance}"),
        "sh",
        "-c",
        &setup_and_doctor_script(),
        "sh",
        &setup_count,
    ])
    .args(setup_args(trigger))
    .args(STARTUP_DOCTOR_ARGS);
    process::run(cmd, vec![], Duration::from_secs(120), cancel)
        .await
        .map_err(|e| {
            let (error, kind) = split_setup_doctor_error(e);
            describe(error, kind)
        })?;
    start_phase(StartPhase::Setup);
    start_phase(StartPhase::Doctor);
    Ok(())
}

static MAINTENANCE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
pub(super) async fn maintenance_wait(
    cancel: CancellationToken,
) -> Result<tokio::sync::MutexGuard<'static, ()>, ShellError> {
    tokio::select! { biased; _ = cancel.cancelled() => Err(ShellError::Cancelled), guard = MAINTENANCE.lock() => Ok(guard) }
}
pub(super) fn maintenance_lock()
-> Result<tokio::sync::MutexGuard<'static, ()>, crate::core::connection::IpcError> {
    MAINTENANCE
        .try_lock()
        .map_err(|_| crate::core::connection::IpcError::new("다른 설치·정리 작업이 진행 중입니다"))
}
pub fn bundled_binary(app: &tauri::AppHandle) -> Result<BundledBinary, ShellError> {
    use tauri::Manager;
    let path = app
        .path()
        .resolve("devbox-linux", tauri::path::BaseDirectory::Resource)
        .map_err(|error| ShellError::Invalid(error.to_string()))?;
    let resource_dir = path
        .parent()
        .ok_or_else(|| ShellError::Invalid("내장 리소스 경로 없음".into()))?;
    crate::core::self_check::validate_resources(resource_dir, env!("CARGO_PKG_VERSION"))?;
    if let Some((sha, size)) = read_bundled_digest(resource_dir)? {
        return Ok(BundledBinary {
            path,
            sha,
            size,
            bytes: None,
        });
    }
    let bytes = std::fs::read(&path)?;
    if bytes.is_empty() {
        return Err(ShellError::Invalid("내장 바이너리가 비어 있습니다".into()));
    }
    let sha = digest(&bytes);
    let size = bytes.len() as u64;
    Ok(BundledBinary {
        path,
        sha,
        size,
        bytes: Some(bytes),
    })
}
/// `trigger` decides whether setup forces the daemon restart; see `SetupTrigger`.
pub async fn apply(
    distro: &str,
    instance: &str,
    binary: BundledBinary,
    trigger: SetupTrigger,
    cancel: CancellationToken,
) -> Result<(), ShellError> {
    let install_cancel = cancel.clone();
    crate::core::deploy::apply_deployment(
        || install(distro, binary, trigger, install_cancel),
        || setup(distro, instance, trigger, cancel),
    )
    .await
}
#[tauri::command]
pub async fn redeploy_wsl(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    conn: tauri::State<'_, super::connection::Connection>,
) -> Result<(), crate::core::connection::IpcError> {
    use crate::core::connection::{INSTANCE, IpcError};
    super::preferences::main_only(&window)?;
    let _guard = maintenance_lock()?;
    let distro = conn.state().ready_distro()?.to_owned();
    let binary = bundled_binary(&app)
        .map_err(|_| IpcError::new("내장 WSL 실행 파일을 확인하지 못했습니다"))?;
    apply(
        &distro,
        INSTANCE,
        binary,
        SetupTrigger::Redeploy,
        conn.operation_cancel(),
    )
    .await
    .map_err(redeploy_failed)
}
