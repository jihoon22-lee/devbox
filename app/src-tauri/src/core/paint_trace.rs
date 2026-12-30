//! SC2 acceptance timing on the native monotonic clock only; renderer clocks are never subtracted.
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

#[path = "paint_trace_output.rs"]
pub mod output;

pub const PENDING_LIMIT: usize = 16;

#[derive(Default)]
pub struct PaletteTraces {
    last: u64,
    pending: VecDeque<(u64, Instant)>,
}
#[derive(Debug, PartialEq, Eq)]
pub enum TraceEnd {
    Elapsed(Duration),
    /// Allocated earlier but already acknowledged or dropped to keep the store bounded.
    Stale,
    Unknown,
}
impl PaletteTraces {
    /// Returns the new trace ID and the oldest pending ID dropped to stay within the limit.
    pub fn allocate(&mut self, now: Instant) -> (u64, Option<u64>) {
        self.last = self.last.saturating_add(1);
        let dropped = if self.pending.len() == PENDING_LIMIT {
            self.pending.pop_front().map(|(id, _)| id)
        } else {
            None
        };
        self.pending.push_back((self.last, now));
        (self.last, dropped)
    }
    pub fn finish(&mut self, id: u64, now: Instant) -> TraceEnd {
        match self.pending.iter().position(|(pending, _)| *pending == id) {
            Some(index) => {
                let (_, started) = self.pending.remove(index).expect("pending trace");
                TraceEnd::Elapsed(now.saturating_duration_since(started))
            }
            None if (1..=self.last).contains(&id) => TraceEnd::Stale,
            None => TraceEnd::Unknown,
        }
    }
}
pub struct FirstData {
    started: Instant,
    reported: bool,
}
impl FirstData {
    pub fn new(started: Instant) -> Self {
        Self {
            started,
            reported: false,
        }
    }
    /// Only the first report in the process carries an elapsed time.
    pub fn finish(&mut self, now: Instant) -> Option<Duration> {
        (!std::mem::replace(&mut self.reported, true))
            .then(|| now.saturating_duration_since(self.started))
    }
}
/// Only count a visible startup if both native window state queries succeeded.
pub fn confirmed_visible(visible: Option<bool>, minimized: Option<bool>) -> bool {
    matches!((visible, minimized), (Some(true), Some(false)))
}

/// Times since process start on the clock of `first-data-painted`. Main window
/// milestones overlap supervision, so compare named milestones, not adjacent
/// lines. Supervisor retries and bridge reconnects repeat their own steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartPhase {
    /// Immediately around the main WebView build, before window configuration.
    MainBuildStart,
    MainBuildEnd,
    /// First gate query received from the main renderer, regardless of readiness.
    MainGateStatus,
    /// First successful main channel attachment, even if the bridge is closed.
    MainRpcAttach,
    /// Supervision began. The main window can still be initializing.
    Supervise,
    /// The distro list from the registry and the saved choice.
    Distro,
    /// A read-only probe may be retried before installation is authorized.
    ProbeStart,
    ProbeSpawned,
    /// Received the shell's first line, before its systemd check is confirmed.
    ProbeShell,
    ProbeTimeout,
    ProbeReaped,
    /// `wsl.exe` 1: PID 1 is systemd.
    Systemd,
    /// The same systemd probe confirmed the user manager.
    UserManager,
    /// The bundled daemon metadata is ready. With a sidecar, the executable can stay unread.
    BundleRead,
    /// The installer has an expected SHA-256 (bundled or computed), before asking WSL.
    BundleHash,
    /// WSL accepted the existing binary, without a transfer.
    InstallKept,
    /// The binary was sent and published.
    InstallSent,
    /// The combined setup and doctor command returned.
    Setup,
    /// The same command confirmed the startup doctor.
    Doctor,
    /// The bridge answered.
    Bridge,
}
impl StartPhase {
    pub fn name(self) -> &'static str {
        match self {
            Self::MainBuildStart => "main-build-start",
            Self::MainBuildEnd => "main-build-end",
            Self::MainGateStatus => "main-gate-status",
            Self::MainRpcAttach => "main-rpc-attach",
            Self::Supervise => "supervise",
            Self::Distro => "distro",
            Self::ProbeStart => "probe-start",
            Self::ProbeSpawned => "probe-spawned",
            Self::ProbeShell => "probe-shell",
            Self::ProbeTimeout => "probe-timeout",
            Self::ProbeReaped => "probe-reaped",
            Self::Systemd => "systemd",
            Self::UserManager => "user-manager",
            Self::BundleRead => "bundle-read",
            Self::BundleHash => "bundle-hash",
            Self::InstallKept => "install-kept",
            Self::InstallSent => "install-sent",
            Self::Setup => "setup",
            Self::Doctor => "doctor",
            Self::Bridge => "bridge",
        }
    }
}
/// Milliseconds since the same instant as SC2. Keep the attempt reaching
/// the first bridge, then ignore further supervisor starts and reconnects.
#[derive(Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupTimings {
    attempts: u32,
    phases: std::collections::BTreeMap<&'static str, u64>,
    first_data: Option<PaintTiming>,
    /// Process-wide stderr markers, independent of the supervisor attempt.
    #[serde(skip)]
    main_seen: std::collections::BTreeSet<&'static str>,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PaintTiming {
    elapsed_ms: u64,
    visible: bool,
}

impl StartupTimings {
    /// Return whether to emit a line. Keep logging reconnects after the snapshot freezes.
    pub fn phase(&mut self, phase: StartPhase, elapsed: Duration) -> bool {
        if matches!(
            phase,
            StartPhase::MainBuildStart
                | StartPhase::MainBuildEnd
                | StartPhase::MainGateStatus
                | StartPhase::MainRpcAttach
        ) {
            return self.main_seen.insert(phase.name());
        }
        if self.phases.contains_key(StartPhase::Bridge.name()) {
            return true;
        }
        if phase == StartPhase::Supervise {
            self.attempts = self.attempts.saturating_add(1);
            self.phases.clear();
        }
        self.phases
            .entry(phase.name())
            .or_insert(elapsed.as_millis() as u64);
        true
    }

    pub fn paint(&mut self, elapsed: Duration, visible: bool) {
        self.first_data.get_or_insert(PaintTiming {
            elapsed_ms: elapsed.as_millis() as u64,
            visible,
        });
    }
}

/// One log line per finished step: identifiers and numbers only.
pub fn start_phase_line(run: u32, phase: StartPhase, elapsed: Duration) -> String {
    format!(
        "start-phase run={run} phase={} elapsed_ms={}",
        phase.name(),
        elapsed.as_millis()
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_start_phase_line_carries_ids_and_numbers_only() {
        assert_eq!(
            start_phase_line(4242, StartPhase::InstallKept, Duration::from_millis(1830)),
            "start-phase run=4242 phase=install-kept elapsed_ms=1830"
        );
        let phases = [
            StartPhase::MainBuildStart,
            StartPhase::MainBuildEnd,
            StartPhase::MainGateStatus,
            StartPhase::MainRpcAttach,
            StartPhase::Supervise,
            StartPhase::Distro,
            StartPhase::ProbeStart,
            StartPhase::ProbeSpawned,
            StartPhase::ProbeShell,
            StartPhase::ProbeTimeout,
            StartPhase::ProbeReaped,
            StartPhase::Systemd,
            StartPhase::UserManager,
            StartPhase::BundleRead,
            StartPhase::BundleHash,
            StartPhase::InstallKept,
            StartPhase::InstallSent,
            StartPhase::Setup,
            StartPhase::Doctor,
            StartPhase::Bridge,
        ];
        let mut names = std::collections::HashSet::new();
        for phase in phases {
            let name = phase.name();
            assert!(
                name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
                "{name}"
            );
            assert!(names.insert(name), "{name}");
            // The acceptance harness reads `first-data-painted` lines by their own prefix.
            assert!(!start_phase_line(1, phase, Duration::ZERO).starts_with("first-data-painted"));
        }
    }
    #[test]
    fn startup_timings_stop_at_first_bridge_and_mark_hidden_agent_paint() {
        let ms = Duration::from_millis;
        let mut report = StartupTimings::default();
        report.phase(StartPhase::Supervise, ms(12));
        report.phase(StartPhase::Distro, ms(20));
        report.phase(StartPhase::Bridge, ms(1150));
        for i in 1..=10_000 {
            report.phase(StartPhase::Bridge, ms(2000 + i));
            report.phase(StartPhase::Supervise, ms(3000 + i));
        }
        report.paint(ms(1512), false);
        report.paint(ms(6400), true);
        assert_eq!(report.phases.len(), 3);
        assert_eq!(report.phases["bridge"], 1150);
        assert_eq!(report.phases["supervise"], 12);
        let encoded = serde_json::to_string(&report).expect("typed timings");
        assert_eq!(
            encoded,
            r#"{"attempts":1,"phases":{"bridge":1150,"distro":20,"supervise":12},"firstData":{"elapsedMs":1512,"visible":false}}"#
        );
    }

    #[test]
    fn startup_retry_does_not_mix_failed_phases_into_the_successful_attempt() {
        let ms = Duration::from_millis;
        let mut report = StartupTimings::default();
        report.phase(StartPhase::Supervise, ms(12));
        report.phase(StartPhase::InstallSent, ms(500));
        report.phase(StartPhase::Supervise, ms(4100));
        report.phase(StartPhase::InstallKept, ms(4600));
        report.phase(StartPhase::Bridge, ms(5000));
        assert_eq!(report.attempts, 2);
        assert_eq!(report.phases["supervise"], 4100);
        assert_eq!(report.phases["install-kept"], 4600);
        assert!(!report.phases.contains_key("install-sent"));
        assert!(report.first_data.is_none());
    }

    #[test]
    fn main_phases_log_once_across_retries_and_stay_out_of_the_supervisor_snapshot() {
        use StartPhase::*;
        let ms = Duration::from_millis;
        let mut report = StartupTimings::default();
        assert!(report.phase(MainBuildStart, ms(9)));
        assert!(report.phase(Supervise, ms(10)));
        assert!(report.phase(Distro, ms(20)));
        assert!(report.phase(MainBuildEnd, ms(500)));
        assert!(report.phase(Supervise, ms(750)));
        assert!(report.phase(Bridge, ms(950)));
        assert!(report.phase(MainGateStatus, ms(1000)));
        assert!(report.phase(MainRpcAttach, ms(1100)));
        assert!(report.phase(Bridge, ms(1200)));
        assert!(report.phase(Supervise, ms(1300)));
        for phase in [MainBuildStart, MainBuildEnd, MainGateStatus, MainRpcAttach] {
            assert!(!report.phase(phase, ms(1400)));
        }
        assert_eq!(
            serde_json::to_string(&report).unwrap(),
            r#"{"attempts":2,"phases":{"bridge":950,"supervise":750},"firstData":null}"#
        );
    }

    #[test]
    fn startup_counts_only_a_confirmed_visible_and_restored_window() {
        for visible in [Some(true), Some(false), None] {
            for minimized in [Some(true), Some(false), None] {
                assert_eq!(
                    confirmed_visible(visible, minimized),
                    visible == Some(true) && minimized == Some(false),
                    "visible={visible:?} minimized={minimized:?}"
                );
            }
        }
    }

    #[test]
    fn startup_minimized_window_is_checked_at_first_data() {
        let native = include_str!("../platform/paint_trace.rs")
            .split_whitespace()
            .collect::<String>();
        assert!(native.contains(
            "letvisible=confirmed_visible(window.is_visible().ok(),window.is_minimized().ok());"
        ));
        assert!(native.contains(".paint(elapsed,visible);"));
        assert!(native.contains("elapsed_ms={}visible={visible}"));
    }

    #[test]
    fn startup_timings_query_is_registered_and_main_window_only() {
        let handlers = include_str!("../lib.rs");
        assert!(handlers.contains("platform::paint_trace::startup_timings,"));
        let source = include_str!("../platform/paint_trace.rs")
            .split_whitespace()
            .collect::<String>();
        let command = source
            .split_once("#[tauri::command]pubfnstartup_timings(")
            .expect("read-only timings command")
            .1
            .split('}')
            .next()
            .expect("command body");
        assert!(command.contains("super::preferences::main_only(&window)?;"));
        assert!(command.contains("Ok("));
    }

    #[test]
    fn native_connection_overlaps_webviews_and_is_guarded_until_setup_succeeds() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../../tauri.conf.json")).expect("app configuration");
        let windows = config["app"]["windows"]
            .as_array()
            .expect("configured windows");
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0]["label"], "main");
        assert_eq!(
            windows[0]["create"], false,
            "avoid Tauri's pre-setup WebView wait"
        );
        assert_eq!(
            windows[0]["visible"], false,
            "apply window settings before reveal"
        );
        let app = include_str!("../lib.rs")
            .split_whitespace()
            .collect::<String>();
        assert_eq!(app.matches("connection::start(").count(), 1);
        let mut rest = app.as_str();
        for mark in [
            "platform::update_runner::entry()",
            "tauri_plugin_single_instance::init(",
            ".setup(|app|",
            "platform::update::initialize(app.handle())",
            "letstartup=connection::start(app.handle().clone());",
            "start_phase(StartPhase::MainBuildStart);",
            "main.build()?;",
            "start_phase(StartPhase::MainBuildEnd);",
            "window::configure_main(app.handle(),focus,minimized)?;",
            "platform::capture::preload(app.handle());",
            "startup.disarm();",
        ] {
            rest = rest
                .split_once(mark)
                .unwrap_or_else(|| panic!("missing or late {mark}"))
                .1;
        }
        let connection = include_str!("../platform/connection.rs")
            .split_whitespace()
            .collect::<String>();
        assert!(connection.contains("connection.0.stop.clone().drop_guard()"));
    }

    #[test]
    fn the_start_logs_its_phases_in_the_order_it_runs_them() {
        // The call sites are Windows-only code: the MSVC check compiles them, and this pins their
        // order. Whitespace is dropped so that formatting cannot hide or fake a match.
        let flat = |source: &str| source.split_whitespace().collect::<String>();
        let ordered = |source: &str, marks: &[&str]| {
            let mut from = 0;
            for mark in marks {
                let at = source[from..]
                    .find(mark)
                    .unwrap_or_else(|| panic!("{mark} is missing or out of order"));
                from += at + mark.len();
            }
        };
        assert!(
            flat(include_str!("../platform/paint_trace.rs"))
                .contains("iftimings.phase(phase,elapsed){OUTPUT.record(")
        );
        ordered(
            &flat(include_str!("../platform/connection.rs")),
            &[
                "pubfngate_status(window:Window,",
                r#"ifwindow.label()=="main"{start_phase(StartPhase::MainGateStatus);}"#,
                "conn.state().gate.clone()",
                "pubfnrpc_attach(",
                "letresult=conn.state().attach(window.label().into(),attachment_id,on_frame);",
                r#"ifwindow.label()=="main"&&result.is_ok(){start_phase(StartPhase::MainRpcAttach);}"#,
                "conn.broadcast(&app);result",
            ],
        );
        ordered(
            &flat(include_str!("../platform/supervisor.rs")),
            &[
                "start_phase(StartPhase::Supervise);",
                "wsl::distros()",
                "start_phase(StartPhase::Distro);",
                "deploy::launch(app,&distro,INSTANCE,trigger,",
                "Some(Event::Ready)=>{",
                "start_phase(StartPhase::Bridge);",
            ],
        );
        ordered(
            &flat(include_str!("deploy_startup.rs")),
            &[
                "mark(StartPhase::ProbeShell);",
                "mark(StartPhase::Systemd);",
                "mark(StartPhase::UserManager);",
                "letbinary=bundle().await?;",
                "mark(StartPhase::BundleRead);",
                "mark(StartPhase::BundleHash);",
                "mark(transfer.phase());",
                "mark(StartPhase::Setup);",
                "mark(StartPhase::Doctor);",
            ],
        );
        ordered(
            &flat(include_str!("../platform/deploy.rs")),
            &[
                "start_phase(StartPhase::BundleHash);",
                "offer_lazy(cmd,Duration::from_secs(120),cancel,",
                "start_phase(transfer.phase());",
                ".args(setup_args(trigger))",
                ".args(STARTUP_DOCTOR_ARGS);",
                "start_phase(StartPhase::Setup);",
                "start_phase(StartPhase::Doctor);",
            ],
        );
    }
    #[test]
    fn palette_trace_is_acknowledged_once_and_unknown_ids_carry_no_elapsed_time() {
        let start = Instant::now();
        let mut traces = PaletteTraces::default();
        let (first, dropped) = traces.allocate(start);
        assert_eq!((first, dropped), (1, None));
        let (second, _) = traces.allocate(start + Duration::from_millis(5));
        assert_eq!(second, 2);
        assert_eq!(
            traces.finish(second, start + Duration::from_millis(45)),
            TraceEnd::Elapsed(Duration::from_millis(40))
        );
        assert_eq!(traces.finish(second, start), TraceEnd::Stale);
        assert_eq!(traces.finish(0, start), TraceEnd::Unknown);
        assert_eq!(traces.finish(99, start), TraceEnd::Unknown);
        assert_eq!(
            traces.finish(first, start + Duration::from_millis(7)),
            TraceEnd::Elapsed(Duration::from_millis(7))
        );
    }
    #[test]
    fn overflow_drops_and_expires_the_oldest_pending_trace() {
        let start = Instant::now();
        let mut traces = PaletteTraces::default();
        for expected in 1..=PENDING_LIMIT as u64 {
            assert_eq!(traces.allocate(start), (expected, None));
        }
        let (next, dropped) = traces.allocate(start);
        assert_eq!((next, dropped), (PENDING_LIMIT as u64 + 1, Some(1)));
        assert_eq!(traces.finish(1, start), TraceEnd::Stale);
        assert_eq!(
            traces.finish(2, start + Duration::from_millis(3)),
            TraceEnd::Elapsed(Duration::from_millis(3))
        );
        assert_eq!(traces.pending.len(), PENDING_LIMIT - 1);
    }
    #[test]
    fn first_data_paint_is_reported_once_per_process() {
        let start = Instant::now();
        let mut first = FirstData::new(start);
        assert_eq!(
            first.finish(start + Duration::from_millis(1200)),
            Some(Duration::from_millis(1200))
        );
        assert_eq!(first.finish(start + Duration::from_millis(1500)), None);
    }
}
