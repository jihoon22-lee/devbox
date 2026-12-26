//! When the scheduler looks again: at an owner's next occurrence, or after a failure.
use crate::RunOwner;
use std::{collections::HashMap, time::Duration};
use tokio::time::Instant;

/// The wall clock is read again at least this often.
const LONGEST_SLEEP: Duration = Duration::from_secs(60);
/// How much further than the monotonic clock the wall clock may go without an outage.
const CLOCK_JUMP_MS: i64 = 5 * 60_000;

pub(crate) enum Wake {
    Startup,
    All,
    Owner(RunOwner),
    Due,
}

/// Calendar occurrences use wall time. An outage must expire independently of
/// wall-clock corrections, and must not turn a late live tick into a missed one.
/// Only a wall clock that ran more than five minutes ahead of the monotonic one does:
/// Devbox stood still in between, as while the PC sleeps, and what it slept through is missed.
#[derive(Clone, Copy)]
pub(crate) struct Retry {
    pub at: Instant,
    seconds: u64,
    pub startup: Option<i64>,
    /// The outage continues until the project can be read and its cursor saved.
    pub unread: bool,
}

impl Retry {
    pub fn after(previous: Option<Self>, startup: Option<i64>) -> Self {
        let seconds = previous.map_or(1, |retry| (retry.seconds * 2).clamp(1, 30));
        Self {
            at: Instant::now() + Duration::from_secs(seconds),
            seconds,
            startup,
            unread: previous.is_some_and(|retry| retry.unread),
        }
    }
    /// Nothing failed; the owner only has to be looked at once more.
    pub fn at_once(startup: Option<i64>) -> Self {
        Self {
            at: Instant::now(),
            seconds: 0,
            startup,
            unread: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Pending {
    /// A clock correction may put a missed occurrence back in the future.
    Occurrence(i64, Option<i64>),
    Retry(Retry),
}

impl Pending {
    pub fn unread(previous: Option<Retry>, cutoff: Option<i64>, now: i64) -> Self {
        // The cutoff is exclusive. A deadline at the failed read itself was missed too.
        let mut retry = Retry::after(previous, cutoff.max(Some(now.saturating_add(1))));
        retry.unread = true;
        Self::Retry(retry)
    }

    pub fn occurrence(at: i64, cutoff: Option<i64>) -> Self {
        Self::Occurrence(at, cutoff.filter(|end| at < *end))
    }

    pub fn ready(self, now: i64, instant: Instant) -> bool {
        match self {
            Self::Occurrence(at, _) => at <= now,
            Self::Retry(retry) => retry.at <= instant,
        }
    }
    /// The startup boundary the next scan of the owner still has to use.
    pub fn startup(self, now: i64) -> Option<i64> {
        match self {
            Self::Occurrence(_, cutoff) => cutoff,
            Self::Retry(retry) if retry.unread => retry.startup.max(Some(now)),
            Self::Retry(retry) => retry.startup,
        }
    }
}

#[derive(Default)]
pub(crate) struct Timers {
    pub owners: HashMap<RunOwner, Pending>,
    pub discovery: Option<Retry>,
    /// The wall and the monotonic clock as the last scan read them.
    clock: Option<(i64, Instant)>,
}

impl Timers {
    /// An explicit check bypasses only the wait, never an outstanding cutoff.
    pub fn reset_for_tick(&mut self) {
        self.clock = None;
        let now = Instant::now();
        if let Some(retry) = &mut self.discovery {
            retry.at = now;
        }
        for pending in self.owners.values_mut() {
            if let Pending::Retry(retry) = pending {
                retry.at = now;
            }
        }
    }

    /// Whether Devbox stood still since the last scan. Then `now` is the startup boundary of
    /// everything that waits, so that a failed read cannot make a missed occurrence a live one.
    pub fn jumped(&mut self, now: i64, instant: Instant) -> bool {
        let Some((wall, monotonic)) = self.clock.replace((now, instant)) else {
            return false;
        };
        let slept = instant.duration_since(monotonic).as_millis() as i64;
        if now.saturating_sub(wall) - slept <= CLOCK_JUMP_MS {
            return false;
        }
        for timer in self.owners.values_mut() {
            *timer = match *timer {
                Pending::Occurrence(_, cutoff) => Pending::Retry(Retry {
                    at: instant,
                    ..Retry::at_once(cutoff.max(Some(now)))
                }),
                Pending::Retry(retry) => Pending::Retry(Retry {
                    startup: retry.startup.max(Some(now)),
                    ..retry
                }),
            };
        }
        if let Some(retry) = &mut self.discovery {
            retry.startup = retry.startup.max(Some(now));
        }
        true
    }

    pub async fn wait(&self, now: i64) -> Wake {
        let instant = Instant::now();
        let deadline = self
            .owners
            .values()
            .map(|item| match item {
                Pending::Occurrence(at, _) => {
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
            tokio::time::sleep_until(at.min(instant + LONGEST_SLEEP)).await;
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
