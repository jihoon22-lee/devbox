//! When the scheduler looks again: at an owner's next occurrence, or after a failure.
use crate::RunOwner;
use std::{collections::HashMap, time::Duration};
use tokio::time::Instant;

pub(crate) enum Wake {
    Startup,
    All,
    Owner(RunOwner),
    Due,
}

/// Calendar occurrences use wall time. An outage must expire independently of
/// wall-clock corrections, and must not turn a late live tick into a missed one.
#[derive(Clone, Copy)]
pub(crate) struct Retry {
    pub at: Instant,
    seconds: u64,
    pub startup: Option<i64>,
}

impl Retry {
    pub fn after(previous: Option<Self>, startup: Option<i64>) -> Self {
        let seconds = previous.map_or(1, |retry| (retry.seconds * 2).min(30));
        Self {
            at: Instant::now() + Duration::from_secs(seconds),
            seconds,
            startup,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Pending {
    Occurrence(i64),
    Retry(Retry),
}

impl Pending {
    pub fn ready(self, now: i64, instant: Instant) -> bool {
        match self {
            Self::Occurrence(at) => at <= now,
            Self::Retry(retry) => retry.at <= instant,
        }
    }
}

#[derive(Default)]
pub(crate) struct Timers {
    pub owners: HashMap<RunOwner, Pending>,
    pub discovery: Option<Retry>,
}

impl Timers {
    pub async fn wait(&self, now: i64) -> Wake {
        let instant = Instant::now();
        let deadline = self
            .owners
            .values()
            .map(|item| match item {
                Pending::Occurrence(at) => {
                    instant + Duration::from_millis(at.saturating_sub(now).max(0) as u64)
                }
                Pending::Retry(retry) => retry.at,
            })
            .chain(self.discovery.map(|retry| retry.at))
            .min();
        let Some(at) = deadline else {
            return std::future::pending().await;
        };
        if at > instant {
            tokio::time::sleep_until(at).await;
        }
        if self
            .discovery
            .is_some_and(|retry| retry.at <= Instant::now())
        {
            Wake::All
        } else {
            Wake::Due
        }
    }
}

#[cfg(test)]
#[test]
fn scheduler_monotonic_backoff_is_bounded() {
    let mut previous = None;
    for seconds in [1, 2, 4, 8, 16, 30, 30] {
        let before = Instant::now();
        let retry = Retry::after(previous, None);
        assert_eq!(retry.seconds, seconds);
        assert!(retry.at >= before + Duration::from_secs(seconds));
        previous = Some(retry);
    }
}
