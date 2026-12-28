//! SC2 acceptance log lines. Both intervals use this process's monotonic `Instant` only, and each
//! includes the renderer's acknowledgement IPC latency, so the logged value is a conservative upper bound.
//! `run` is the app process ID, binding shortcut and cold-start samples to one process run.
//! `start-phase` lines break the cold start into its steps on the same clock.
use crate::core::{
    connection::IpcError,
    paint_trace::{
        FirstData, PaletteTraces, StartPhase, StartupTimings, TraceEnd, confirmed_visible,
        output::TraceOutput, start_phase_line,
    },
};
use serde::Deserialize;
use std::{
    sync::{LazyLock, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, State, WebviewWindow};

pub struct PaintTrace {
    palette: Mutex<PaletteTraces>,
    first_data: Mutex<FirstData>,
}
/// The process start that `first-data-painted` measures from; start phases share it.
static STARTED: OnceLock<Instant> = OnceLock::new();
static TIMINGS: LazyLock<Mutex<StartupTimings>> = LazyLock::new(Mutex::default);
static OUTPUT: LazyLock<TraceOutput> = LazyLock::new(|| TraceOutput::new(std::io::stderr()));

/// Tauri exits the process after the last event. Give the writer the same
/// shutdown allowance as the supervisor, even if startup never reached ready.
pub fn finish() {
    let _ = OUTPUT.flush(Duration::from_secs(5));
}

impl PaintTrace {
    pub fn new(started: Instant) -> Self {
        let _ = STARTED.set(started);
        Self {
            palette: Mutex::default(),
            first_data: Mutex::new(FirstData::new(started)),
        }
    }
}
/// One `start-phase` line for a finished step of the start sequence.
pub fn start_phase(phase: StartPhase) {
    if let Some(started) = STARTED.get() {
        let elapsed = started.elapsed();
        let mut timings = TIMINGS.lock().unwrap_or_else(|e| e.into_inner());
        if timings.phase(phase, elapsed) {
            OUTPUT.record(start_phase_line(std::process::id(), phase, elapsed));
        }
    }
}
#[tauri::command]
pub fn startup_timings(window: WebviewWindow) -> Result<StartupTimings, IpcError> {
    super::preferences::main_only(&window)?;
    Ok(TIMINGS.lock().unwrap_or_else(|e| e.into_inner()).clone())
}

pub fn palette_trace(app: &AppHandle, received: Instant) -> u64 {
    let state = app.state::<PaintTrace>();
    let mut traces = state.palette.lock().unwrap_or_else(|e| e.into_inner());
    let (trace, dropped) = traces.allocate(received);
    if let Some(dropped) = dropped {
        eprintln!(
            "palette-trace-dropped run={} trace={dropped}",
            std::process::id()
        );
    }
    trace
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PaletteOutcome {
    Painted,
    AlreadyOpen,
}
#[tauri::command]
pub fn palette_painted(
    window: WebviewWindow,
    state: State<'_, PaintTrace>,
    trace_id: u64,
    outcome: PaletteOutcome,
    deferred: bool,
) -> Result<(), IpcError> {
    super::preferences::main_only(&window)?;
    let now = Instant::now();
    let run = std::process::id();
    let outcome = match outcome {
        PaletteOutcome::Painted => "painted",
        PaletteOutcome::AlreadyOpen => "already-open",
    };
    // A deferred sample waited behind another dialog; the deferral is included and flagged.
    match state
        .palette
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .finish(trace_id, now)
    {
        TraceEnd::Elapsed(elapsed) => eprintln!(
            "palette-painted run={run} trace={trace_id} outcome={outcome} deferred={deferred} elapsed_ms={}",
            elapsed.as_millis()
        ),
        TraceEnd::Stale => {
            eprintln!("palette-painted run={run} trace={trace_id} outcome=stale ignored")
        }
        TraceEnd::Unknown => {
            eprintln!("palette-painted run={run} trace={trace_id} outcome=unknown ignored")
        }
    }
    Ok(())
}
#[tauri::command]
pub fn first_data_painted(
    window: WebviewWindow,
    state: State<'_, PaintTrace>,
) -> Result<(), IpcError> {
    super::preferences::main_only(&window)?;
    let now = Instant::now();
    if let Some(elapsed) = state
        .first_data
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .finish(now)
    {
        // Windows may report a minimized window as visible.
        let visible = confirmed_visible(window.is_visible().ok(), window.is_minimized().ok());
        let mut timings = TIMINGS.lock().unwrap_or_else(|e| e.into_inner());
        timings.paint(elapsed, visible);
        OUTPUT.record(format!(
            "first-data-painted run={} elapsed_ms={} visible={visible}",
            std::process::id(),
            elapsed.as_millis()
        ));
        drop(timings);
        super::capture::first_paint(window.app_handle());
    }
    Ok(())
}
