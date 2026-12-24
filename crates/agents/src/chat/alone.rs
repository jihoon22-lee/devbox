//! A tool that cannot be opened twice at once for the first time (`Tool::opens_alone`): its
//! conversations take turns until the first of this daemon has opened or failed.

use super::locked;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum First {
    /// A conversation has the turn.
    Opening,
    /// Nobody waits any more.
    Over,
}

/// By the tool's name in the store.
#[derive(Clone, Default)]
pub(super) struct Firsts(Arc<Mutex<HashMap<String, First>>>);

impl Firsts {
    /// `None` while another conversation has the turn.
    pub(super) fn turn(&self, tool: &str) -> Option<Turn> {
        let mut firsts = locked(&self.0);
        match firsts.get(tool) {
            Some(First::Opening) => return None,
            Some(First::Over) => {}
            None => {
                firsts.insert(tool.to_owned(), First::Opening);
            }
        }
        Some(Turn {
            firsts: self.clone(),
            tool: tool.to_owned(),
        })
    }
}

/// The conversation that has it may start its tool. Dropped before [`Turn::over`], as when the
/// tool did not even start, it goes to the next one.
pub(super) struct Turn {
    firsts: Firsts,
    tool: String,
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
        if firsts.get(&self.tool) == Some(&First::Opening) {
            firsts.remove(&self.tool);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_after_another_until_the_first_is_over() {
        let firsts = Firsts::default();
        let first = firsts.turn("a").expect("the first turn");
        assert!(firsts.turn("a").is_none());
        assert!(firsts.turn("b").is_some(), "each tool has its own");
        drop(first);
        let second = firsts.turn("a").expect("it was passed on");
        assert!(firsts.turn("a").is_none());
        second.over();
        let all = [firsts.turn("a"), firsts.turn("a")];
        assert!(all.iter().all(Option::is_some));
        drop(all);
        assert!(firsts.turn("a").is_some());
    }
}
