//! Fixture helpers shared by test code across the workspace. Never a runtime dependency.

mod executable;
#[cfg(unix)]
mod hostile_repo;
mod tmux;

pub use executable::write_executable;
#[cfg(unix)]
pub use hostile_repo::{Markers, OUTSIDE_SECRET, hostile_repo, old_git};
pub use tmux::{TmuxCleanup, kill_tmux_server};
