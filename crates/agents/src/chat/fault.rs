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
/// How long a conversation has the turn to open its tool alone, and waits for it at most. A tool
/// that starts at once has opened or failed by then.
const ALONE: Duration = Duration::from_secs(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    EndCheck,
    WorkScanned,
    DelegationRead,
    DelegationHeld,
    DelegationSaved,
    #[cfg(test)]
    CallWaiting,
    CallRetry,
    DeferRetry,
    StatusHolding,
    ChildChecked,
    CallsStored,
    TellReady,
    TellSent,
    SeatHeld,
    SeatBound,
    HostReattach,
    ChildWrite,
    ChildPrepare,
    #[cfg(test)]
    BoundCheckout,
    #[cfg(test)]
    BoundChatLaunch,
    StopStored,
    BeforeLaunch,
    StartStored,
    HostStarted,
    SendStored,
    SendWritten,
    ApplyStored,
    AnswerStored,
    SetStored,
    CompactStored,
    ReopenCleared,
    ReopenStored,
    CloseStopped,
    IdleStopping,
    StepPanic,
    StorePanic,
    /// The second task of a request to delete is deleted, but not its folder and its words.
    DeleteSecond,
    /// The same of the first, while the index has only its first batch of the task.
    DeleteHalfIndexed,
}

impl Fault {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::EndCheck => "end.check",
            Self::WorkScanned => "work.scanned",
            Self::DelegationRead => "delegation.read",
            Self::DelegationHeld => "delegation.held",
            Self::DelegationSaved => "delegation.saved",
            #[cfg(test)]
            Self::CallWaiting => "call.waiting",
            Self::CallRetry => "call.retry",
            Self::DeferRetry => "defer.retry",
            Self::StatusHolding => "status.holding",
            Self::ChildChecked => "child.checked",
            Self::TellReady => "tell.ready",
            Self::TellSent => "tell.sent",
            Self::CallsStored => "calls.stored",
            Self::SeatHeld => "seat.held",
            Self::SeatBound => "seat.bound",
            Self::HostReattach => "host.reattach",
            Self::ChildWrite => "child.write",
            Self::ChildPrepare => "child.prepare",
            #[cfg(test)]
            Self::BoundCheckout => "start.bound_checkout",
            #[cfg(test)]
            Self::BoundChatLaunch => "start.bound_chat_launch",
            Self::StopStored => "stop.stored",
            Self::BeforeLaunch => "before.launch",
            Self::StartStored => "start.stored",
            Self::HostStarted => "host.started",
            Self::SendStored => "send.stored",
            Self::SendWritten => "send.written",
            Self::ApplyStored => "apply.stored",
            Self::AnswerStored => "answer.stored",
            Self::SetStored => "set.stored",
            Self::CompactStored => "compact.stored",
            Self::ReopenCleared => "reopen.cleared",
            Self::ReopenStored => "reopen.stored",
            Self::CloseStopped => "close.stopped",
            Self::IdleStopping => "idle.stopping",
            Self::StepPanic => "step.panic",
            Self::StorePanic => "store.panic",
            Self::DeleteSecond => "delete.second",
            Self::DeleteHalfIndexed => "delete.half_indexed",
        }
    }
}

impl AgentsService {
    fn test_only(&self) -> bool {
        cfg!(debug_assertions) && self.paths.instance.is_test()
    }

    /// Leave generation zero in place until the test releases the preparation.
    pub(crate) async fn wait_before_launch(&self) {
        if self.stops_at(Fault::BeforeLaunch) {
            let gate = self.paths.home.join("launch");
            let until = Instant::now() + OPENING;
            while !gate.exists() && !self.stop.is_cancelled() && Instant::now() < until {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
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

    /// The milliseconds a test has set as `name`.
    pub(super) fn test_limit(&self, name: &str) -> Option<Duration> {
        let set = self.test_only().then(|| std::env::var(name).ok());
        set.flatten()?.parse().ok().map(Duration::from_millis)
    }

    pub(super) fn delegate_way(
        &self,
        mut way: devbox_harness::delegate::DelegateWay,
    ) -> devbox_harness::delegate::DelegateWay {
        if self.test_only()
            && std::env::var_os("DEVBOX_TEST_NO_AGAIN").is_some()
            && let devbox_harness::delegate::DelegateWay::Server { again, .. } = &mut way
        {
            *again = false;
        }
        way
    }

    /// Whether the daemon ends right after the commit of the deletion that is about to be written.
    pub(crate) fn stops_at_deletion(&self) -> bool {
        static BEFORE: AtomicBool = AtomicBool::new(false);
        self.stops_at(Fault::DeleteHalfIndexed)
            || (self.stops_at(Fault::DeleteSecond) && BEFORE.swap(true, Ordering::SeqCst))
    }

    /// Brings the limit for a tool to open closer when a test asks for it.
    pub(super) fn shorten_open(&self, until: &mut Option<Instant>) {
        if let (Some(limit), Some(until)) = (self.test_limit("DEVBOX_TEST_OPEN_MS"), until) {
            *until = (*until).min(Instant::now() + limit);
        }
    }

    /// How long a conversation may rest before its tool is ended, zero for ever. A test may
    /// shorten a limit that is there.
    pub(super) fn idle_limit(&self) -> Duration {
        let minutes = u64::from(self.conversations.idle_stop_minutes);
        let limit = Duration::from_secs(minutes * 60);
        let shortened = self.test_limit("DEVBOX_TEST_IDLE_MS");
        shortened.filter(|_| minutes > 0).unwrap_or(limit)
    }

    /// The limit on the opening values; a test may shorten it.
    pub(crate) fn opening_limit(&self) -> Duration {
        self.test_limit("DEVBOX_TEST_OPENING_MS").unwrap_or(OPENING)
    }

    /// The limit on a turn to open a tool alone and on the wait for it; a test may shorten it.
    pub(super) fn turn_limit(&self) -> Duration {
        self.test_limit("DEVBOX_TEST_TURN_MS").unwrap_or(ALONE)
    }
}
