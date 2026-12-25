//! A tool that cannot be opened twice at once for the first time (`Tool::opens_alone`): its
//! conversations take turns until the first of this daemon has opened or failed. A turn has an end,
//! and so has the wait for one (`AgentsService::turn_limit`): what comes before the tool, like the
//! commands that prepare its folder, can take any time.

use super::locked;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::time::{Duration, Instant};

enum First {
    /// A conversation has the turn, but no longer than `until`.
    Opening { by: Arc<()>, until: Instant },
    /// Nobody waits any more.
    Over,
}

/// By the tool's name in the store.
#[derive(Clone, Default)]
pub(super) struct Firsts(Arc<Mutex<HashMap<String, First>>>);

impl Firsts {
    /// `None` while another conversation has the turn, unless it is taken over `anyway`. It is had
    /// for `limit`.
    pub(super) fn turn(&self, tool: &str, limit: Duration, anyway: bool) -> Option<Turn> {
        let now = Instant::now();
        let mut firsts = locked(&self.0);
        let first = firsts.get(tool);
        if !anyway && matches!(first, Some(First::Opening { until, .. }) if *until > now) {
            return None;
        }
        let by = Arc::new(());
        if !matches!(first, Some(First::Over)) {
            let (by, until) = (by.clone(), now + limit);
            firsts.insert(tool.to_owned(), First::Opening { by, until });
        }
        Some(Turn {
            firsts: self.clone(),
            tool: tool.to_owned(),
            by,
        })
    }

    /// Whether the first opening of the tool is behind it, so that nobody waits any more.
    pub(super) fn over(&self, tool: &str) -> bool {
        matches!(locked(&self.0).get(tool), Some(First::Over))
    }
}

/// The conversation that has it may start its tool. Dropped before [`Turn::over`], as when the
/// tool did not even start, it goes to the next one.
pub(super) struct Turn {
    firsts: Firsts,
    tool: String,
    by: Arc<()>,
}

impl Turn {
    /// The tool has opened, or has said that it cannot.
    pub(super) fn over(self) {
        locked(&self.firsts.0).insert(self.tool.clone(), First::Over);
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut firsts = locked(&self.firsts.0);
        let mine =
            |first: &First| matches!(first, First::Opening { by, .. } if Arc::ptr_eq(by, &self.by));
        if firsts.get(&self.tool).is_some_and(mine) {
            firsts.remove(&self.tool);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: Duration = Duration::from_secs(100);

    /// What `turn` answers to a conversation that comes now.
    fn asks(firsts: &Firsts, tool: &str) -> Option<Turn> {
        firsts.turn(tool, LIMIT, false)
    }

    #[test]
    fn one_after_another_until_the_first_is_over() {
        let firsts = Firsts::default();
        let first = asks(&firsts, "a").expect("the first turn");
        assert!(asks(&firsts, "a").is_none());
        assert!(asks(&firsts, "b").is_some(), "each tool has its own");
        drop(first);
        let second = asks(&firsts, "a").expect("it was passed on");
        assert!(asks(&firsts, "a").is_none());
        second.over();
        let all = [asks(&firsts, "a"), asks(&firsts, "a")];
        assert!(all.iter().all(Option::is_some));
        drop(all);
        assert!(asks(&firsts, "a").is_some());
    }

    /// Whoever had it before gives back nothing that is another's by then, but its tool opens for
    /// all of them.
    #[test]
    fn a_turn_is_had_until_its_time_is_over_or_it_is_taken_over() {
        for anyway in [false, true] {
            let firsts = Firsts::default();
            let limit = if anyway { LIMIT } else { Duration::ZERO };
            let first = firsts.turn("a", limit, false).expect("the first turn");
            let second = firsts.turn("a", LIMIT, anyway);
            let second = second.expect("the next turn");
            assert!(asks(&firsts, "a").is_none(), "{anyway}");
            drop(first);
            assert!(asks(&firsts, "a").is_none(), "{anyway}");
            let third = firsts.turn("a", LIMIT, true).expect("the last turn");
            second.over();
            drop(third);
            let all = [asks(&firsts, "a"), asks(&firsts, "a")];
            assert!(all.iter().all(Option::is_some), "{anyway}");
        }
    }
}
