//! Named stopping points between the steps of a conversation, for tests. They work only in debug
//! builds of `test-*` instances.

use crate::service::AgentsService;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::time::Instant;

/// How long the opening values may take.
const OPENING: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    StartStored,
    HostStarted,
    SendStored,
    SendWritten,
    ApplyStored,
    AnswerStored,
    SetStored,
    CompactStored,
    ReopenStored,
    CloseStopped,
    IdleStopping,
    StepPanic,
    StorePanic,
}

impl Fault {
    fn name(self) -> &'static str {
        match self {
            Self::StartStored => "start.stored",
            Self::HostStarted => "host.started",
            Self::SendStored => "send.stored",
            Self::SendWritten => "send.written",
            Self::ApplyStored => "apply.stored",
            Self::AnswerStored => "answer.stored",
            Self::SetStored => "set.stored",
            Self::CompactStored => "compact.stored",
            Self::ReopenStored => "reopen.stored",
            Self::CloseStopped => "close.stopped",
            Self::IdleStopping => "idle.stopping",
            Self::StepPanic => "step.panic",
            Self::StorePanic => "store.panic",
        }
    }
}

impl AgentsService {
    fn test_only(&self) -> bool {
        cfg!(debug_assertions) && self.paths.instance.is_test()
    }

    /// Whether `DEVBOX_TEST_FAULT` names `point`.
    pub(crate) fn stops_at(&self, point: Fault) -> bool {
        self.test_only()
            && std::env::var_os("DEVBOX_TEST_FAULT").is_some_and(|name| name == point.name())
    }

    /// Ends the daemon here when the test asked for it. The two panics happen once.
    pub(crate) fn reached(&self, point: Fault) {
        static PANICKED: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
        if !self.stops_at(point) {
            return;
        }
        let once = match point {
            Fault::StepPanic => &PANICKED[0],
            Fault::StorePanic => &PANICKED[1],
            _ => std::process::abort(),
        };
        if !once.swap(true, Ordering::SeqCst) {
            panic!("PRIVATE-text");
        }
    }

    /// Brings the limit for a tool to open closer when a test asks for it.
    pub(super) fn shorten_open(&self, until: &mut Option<Instant>) {
        let limit: Option<u64> = self
            .test_only()
            .then(|| std::env::var("DEVBOX_TEST_OPEN_MS").ok()?.parse().ok())
            .flatten();
        if let (Some(limit), Some(until)) = (limit, until) {
            *until = (*until).min(Instant::now() + Duration::from_millis(limit));
        }
    }

    /// How long a conversation may rest before its tool is ended, zero for ever. A test may
    /// shorten a limit that is there.
    pub(super) fn idle_limit(&self) -> Duration {
        let minutes = u64::from(self.conversations.idle_stop_minutes);
        let shortened = (self.test_only() && minutes > 0)
            .then(|| std::env::var("DEVBOX_TEST_IDLE_MS").ok()?.parse().ok())
            .flatten();
        shortened.map_or(Duration::from_secs(minutes * 60), Duration::from_millis)
    }

    /// The limit on the opening values; a test may shorten it.
    pub(super) fn opening_limit(&self) -> Duration {
        let shortened = self
            .test_only()
            .then(|| std::env::var("DEVBOX_TEST_OPENING_MS").ok()?.parse().ok())
            .flatten();
        shortened.map_or(OPENING, Duration::from_millis)
    }
}
